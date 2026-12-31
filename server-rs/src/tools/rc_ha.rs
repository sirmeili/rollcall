//! `rc-ha check`: check the Home Assistant link against a real Home Assistant.
//!
//! It uses the Home Assistant settings the server uses (a value saved on the Settings page wins
//! over server/.env), reads the server's retained messages from the broker, and compares them with
//! the entities Home Assistant shows. It prints counts and states only, never an address, user
//! name, password or token, and changes nothing unless `--event` asks it to fire one test event.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::time::Duration;

use regex::Regex;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};

use super::arguments::{self, Command, Opt, Takes, Tool};
use super::failed;
use super::saved::Saved;
use crate::app_settings::{Current, HOME_ASSISTANT, Source};
use crate::home_assistant::broker::{self, Outcome};
use crate::home_assistant::{
    AVAILABILITY_TOPIC, Broker, Config, DEVICE_NAME, Entered, LOW_FILAMENT, LOW_STOCK_TOPIC, NODE,
    ONLINE, Problem, Rest, TOTALS, TOTALS_TOPIC, config_topic,
};
use crate::mqtt::MqttError;
use crate::python;

const CHECK_EVENT: &str = "rollcall_check";

const TOOL: Tool = Tool {
    itself: Command {
        name: "rc-ha",
        help: include_str!("help/rc-ha.txt"),
        options: &[],
        positional: None,
    },
    commands: &[("check", CHECK)],
};

const CHECK: Command = Command {
    name: "rc-ha check",
    help: include_str!("help/rc-ha-check.txt"),
    options: &[
        Opt {
            name: "--event",
            takes: Takes::Nothing,
            required: false,
        },
        Opt {
            name: "--seconds",
            takes: Takes::One(seconds),
            required: false,
        },
    ],
    positional: None,
};

fn seconds(text: &str) -> Result<(), String> {
    arguments::seconds(text).map(|_| ())
}

pub async fn run(arguments: &[String]) -> ExitCode {
    let (_, given) = match TOOL.parse(arguments) {
        Ok(parsed) => parsed,
        Err(stop) => return stop.tell(),
    };
    let seconds = given.one("--seconds").map_or(Ok(3.0), arguments::seconds);
    let seconds = how_long(seconds.unwrap_or(0.0));
    let read = async {
        let saved = Saved::read()?;
        saved.group(HOME_ASSISTANT).await
    };
    let (settings, found_database) = match read.await {
        Ok(read) => read,
        Err(error) => return failed("rc-ha", error),
    };
    let lines = check(settings, found_database, given.has("--event"), seconds).await;
    for line in &lines.lines {
        println!("{line}");
    }
    if lines.ok {
        println!("Result: all checks passed");
        ExitCode::SUCCESS
    } else {
        println!("Result: problems found (marked above)");
        ExitCode::FAILURE
    }
}

/// How long to wait for the retained messages, as Python's `asyncio.timeout` took it: none for
/// nothing at all, or a wait too long to count, such as `inf` or `nan`. One past the clock's
/// end is none too (`read_retained`).
fn how_long(seconds: f64) -> Option<Duration> {
    if seconds.is_nan() {
        return None;
    }
    Duration::try_from_secs_f64(seconds.max(0.0)).ok()
}

/// Lines to print, and whether every check passed.
struct Report {
    lines: Vec<String>,
    ok: bool,
}

impl Report {
    fn add(&mut self, line: String) {
        self.lines.push(line);
    }

    fn problem(&mut self, line: String) {
        self.lines.push(format!("{line}  <-- problem"));
        self.ok = false;
    }

    fn add_if(&mut self, line: String, ok: bool) {
        if ok {
            self.add(line);
        } else {
            self.problem(line);
        }
    }
}

async fn check(
    settings: Vec<Current>,
    found_database: bool,
    fire_event: bool,
    seconds: Option<Duration>,
) -> Report {
    let mut report = Report {
        lines: Vec::new(),
        ok: true,
    };
    settings_report(&mut report, &settings, found_database);
    let config = Config::of(settings, &Entered::default(), |warning| {
        eprintln!("WARNING: {warning}");
    });
    let mut retained = None;
    match &config.broker {
        None => report.problem("Broker: not set (entities are off)".to_owned()),
        Some(broker) => match read_retained(broker, &config.prefix, seconds).await {
            Err(error) => {
                let problem = match Outcome::of(&error) {
                    Outcome::Refused => "refused the user name or password",
                    Outcome::Error => "error",
                    Outcome::Unreachable => "unreachable",
                };
                report.problem(format!("Broker: {problem}"));
            }
            Ok(found) => {
                report.add("Broker: connected".to_owned());
                broker_report(&mut report, &found, &config.prefix);
                retained = Some(found);
            }
        },
    }
    match &config.rest {
        None => report.problem("Home Assistant: address or token not set (events are off)".into()),
        Some(rest) => match rest.check().await {
            Err(error) => {
                let problem = match error.problem {
                    Problem::Unreachable => "unreachable",
                    Problem::Refused => "refused the token",
                    Problem::Error => "error",
                };
                report.problem(format!("Home Assistant: {problem}"));
            }
            Ok(()) => {
                report.add("Home Assistant: token accepted".to_owned());
                home_assistant_report(&mut report, rest, retained.as_ref(), fire_event).await;
            }
        },
    }
    report
}

fn settings_report(report: &mut Report, settings: &[Current], found_database: bool) {
    let count = |wanted: Source| {
        let found = settings.iter().filter(|setting| setting.source == wanted);
        found.count()
    };
    let note = if found_database {
        ""
    } else {
        " (server database not found: .env only)"
    };
    report.add(format!(
        "Settings: {} saved in the app, {} from .env, {} default{note}",
        count(Source::App),
        count(Source::Env),
        count(Source::Default)
    ));
    let unreadable: Vec<&str> = settings
        .iter()
        .filter(|setting| setting.is_unreadable)
        .map(|setting| setting.definition.key)
        .collect();
    if !unreadable.is_empty() {
        let keys = unreadable.join(", ");
        report.problem(format!(
            "  Saved secrets that can't be read (enter them again): {keys}"
        ));
    }
}

/// The five entities: where each is configured, its name, and the field of the totals message
/// that it shows. Low filament has none.
fn entities(prefix: &str) -> Vec<(String, String, &'static str, Option<&'static str>)> {
    let totals = TOTALS.iter().map(|(id, name, key, _)| {
        (
            config_topic(prefix, "sensor", id),
            "sensor",
            *name,
            Some(*key),
        )
    });
    let low = (
        config_topic(prefix, "binary_sensor", LOW_FILAMENT.0),
        "binary_sensor",
        LOW_FILAMENT.1,
        None,
    );
    totals
        .chain([low])
        .map(|(topic, component, name, key)| (topic, component.to_owned(), name, key))
        .collect()
}

/// The server's retained messages, by topic: its discovery messages and the three state topics.
async fn read_retained(
    broker: &Broker,
    prefix: &str,
    seconds: Option<Duration>,
) -> Result<BTreeMap<String, String>, MqttError> {
    let id = broker::client_id("rollcall-check")?;
    let mut session = broker::open(broker, id, false).await?;
    let topics = [
        format!("{prefix}/+/{NODE}/+/config"),
        AVAILABILITY_TOPIC.to_owned(),
        TOTALS_TOPIC.to_owned(),
        LOW_STOCK_TOPIC.to_owned(),
    ];
    for topic in &topics {
        session.subscribe_and_wait(topic).await?;
    }
    // Retained messages come straight after subscribing.
    let end = seconds.and_then(|seconds| Instant::now().checked_add(seconds));
    let mut seen = BTreeMap::new();
    loop {
        let message = match end {
            Some(end) => match timeout_at(end, session.next()).await {
                Ok(message) => message,
                Err(_) => break,
            },
            None => session.next().await,
        };
        let message = message?;
        if message.retain {
            let payload = String::from_utf8_lossy(&message.payload).into_owned();
            seen.insert(message.topic, payload);
        }
    }
    session.disconnect().await;
    Ok(seen)
}

/// The object, if the text is a JSON object.
fn object(text: Option<&String>) -> Option<serde_json::Map<String, Value>> {
    match serde_json::from_str(text?) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}

/// Whether Python takes the value as true.
fn is_true(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(fields)) => !fields.is_empty(),
    }
}

/// Whether the server's discovery and state messages are on the broker.
fn broker_report(report: &mut Report, retained: &BTreeMap<String, String>, prefix: &str) {
    let entities = entities(prefix);
    let found = entities
        .iter()
        .filter(|(topic, ..)| retained.contains_key(topic));
    let found = found.count();
    let all = entities.len();
    report.add_if(
        format!("  Discovery: {found} of {all} entities"),
        found == all,
    );
    for (topic, _, name, _) in &entities {
        if !retained.contains_key(topic) {
            report.problem(format!("    missing: {name}"));
        }
    }
    let request = Regex::new(&format!(r"^.+/sensor/{NODE}/printer_\d+_request/config$"));
    let request = request.expect("the pattern is right");
    let requests = retained
        .keys()
        .filter(|topic| request.is_match(topic))
        .count();
    if requests > 0 {
        report.add(format!("  Printer request sensors: {requests}"));
    }
    let configs = retained.keys().filter(|topic| topic.ends_with("/config"));
    let extra = configs.count().saturating_sub(found + requests);
    if extra > 0 {
        report.problem(format!("  Old discovery messages still retained: {extra}"));
    }
    let availability = retained.get(AVAILABILITY_TOPIC);
    let shown = availability.filter(|text| !text.is_empty());
    report.add_if(
        format!(
            "  Availability: {}",
            shown.map_or("not published", String::as_str)
        ),
        availability.is_some_and(|text| text == ONLINE),
    );
    match object(retained.get(TOTALS_TOPIC)) {
        None => report.problem("  Totals: not published".to_owned()),
        Some(totals) => {
            let field = |key: &str| totals.get(key).map_or("?".to_owned(), python::str);
            report.add(format!(
                "  Totals: {} spools, {} open, {} sealed, {} in review",
                field("spools"),
                field("open"),
                field("sealed"),
                field("in_review")
            ));
        }
    }
    match object(retained.get(LOW_STOCK_TOPIC)) {
        None => report.problem("  Low filament: not published".to_owned()),
        Some(low) => {
            let count = low.get("count").cloned().unwrap_or(json!(0));
            let is_one = count.as_f64() == Some(1.0) || count == Value::Bool(true);
            let noun = if is_one { "product" } else { "products" };
            let on = if is_true(low.get("low")) { "on" } else { "off" };
            let count = python::str(&count);
            report.add(format!("  Low filament: {on} ({count} {noun} low)"));
        }
    }
}

/// Each entity as Home Assistant shows it, compared with the broker when it was read, and the
/// test event if it was asked for.
async fn home_assistant_report(
    report: &mut Report,
    rest: &Rest,
    retained: Option<&BTreeMap<String, String>>,
    fire_event: bool,
) {
    match rest.states().await {
        Err(_) => report.problem("  Could not read the entity states".to_owned()),
        Ok(states) => {
            for (_, component, name, key) in entities("") {
                let Some(state) = find_entity(&states, &component, name) else {
                    report.problem(format!("  {name}: not found in Home Assistant"));
                    continue;
                };
                let shown = python::str(state.get("state").unwrap_or(&Value::Null));
                let expected = retained.and_then(|retained| expected_state(key, retained));
                match expected {
                    None => report.add(format!("  {name}: {shown}")),
                    Some(expected) if is_same(&shown, &expected) => {
                        report.add(format!("  {name}: {shown} (matches the broker)"));
                    }
                    // The server publishes within about 5 seconds, so a difference can be a
                    // change that is still on its way: run the check again to be sure.
                    Some(expected) => {
                        report.problem(format!("  {name}: {shown}, the broker has {expected}"));
                    }
                }
            }
        }
    }
    if fire_event {
        let data = json!({"source": "rc-ha check"});
        match rest.fire(CHECK_EVENT, &data).await {
            Err(_) => report.problem(format!("Event: {CHECK_EVENT} could not be fired")),
            Ok(()) => report.add(format!(
                "Event: {CHECK_EVENT} fired (see Developer tools > Events)"
            )),
        }
    }
}

/// Home Assistant names an entity of a named device "<device> <entity>", and its ID after that
/// name, unless someone renamed it. Both are tried.
fn find_entity<'a>(states: &'a [Value], component: &str, name: &str) -> Option<&'a Value> {
    let friendly = format!("{DEVICE_NAME} {name}");
    let id = format!(
        "{component}.{NODE}_{}",
        name.to_lowercase().replace(' ', "_")
    );
    states.iter().find(|state| {
        let shown = state
            .get("attributes")
            .and_then(|it| it.get("friendly_name"));
        shown.and_then(Value::as_str) == Some(friendly.as_str())
            || state.get("entity_id").and_then(Value::as_str) == Some(id.as_str())
    })
}

/// The state Home Assistant should show for an entity, from the broker's messages.
fn expected_state(key: Option<&str>, retained: &BTreeMap<String, String>) -> Option<String> {
    if retained.get(AVAILABILITY_TOPIC).map(String::as_str) != Some(ONLINE) {
        return Some("unavailable".to_owned());
    }
    let Some(key) = key else {
        let low = object(retained.get(LOW_STOCK_TOPIC))?;
        return Some(if is_true(low.get("low")) { "on" } else { "off" }.to_owned());
    };
    let totals = object(retained.get(TOTALS_TOPIC))?;
    let value = totals.get(key).filter(|value| !value.is_null())?;
    Some(python::str(value))
}

/// The same text, or the same number.
fn is_same(shown: &str, expected: &str) -> bool {
    let number = |text: &str| text.trim().replace('_', "").parse::<f64>().ok();
    shown == expected || number(shown).is_some_and(|shown| Some(shown) == number(expected))
}
