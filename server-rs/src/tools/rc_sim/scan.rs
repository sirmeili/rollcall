//! `rc-sim scan`.

use std::env;
use std::process::ExitCode;

use serde_json::Value;

use super::client::{Scan, parse_uuid, post};
use super::when;
use super::{ACTIONS, NOT_POSSIBLE};
use crate::python::{indented_json, str};
use crate::tools::arguments::Arguments;
use crate::tools::dumps::{expand, file_name, is_pattern, load_dump};

const SERVER: &str = "http://localhost:8000";

pub async fn run(given: &Arguments) -> ExitCode {
    let value = |option, variable| {
        let value = given.one(option).map(str::to_owned);
        value.or_else(|| env::var(variable).ok())
    };
    let at = given.one("--at").and_then(when::parse);
    let event_id = given.one("--event-id").and_then(parse_uuid);
    let Some(token) = value("--token", "RC_TOKEN").filter(|token| !token.is_empty()) else {
        return refuse("a device token is needed: use --token or set RC_TOKEN");
    };
    if at.as_ref().is_some_and(|at| !at.has_zone) {
        return refuse("--at needs a timezone, e.g. 2026-11-01T09:00:00+00:00");
    }
    if event_id.is_some() && given.positional.len() > 1 {
        return refuse("--event-id can only be used with one dump");
    }
    let server = value("--server", "RC_SERVER").unwrap_or(SERVER.to_owned());
    let device_id = value("--device-id", "RC_DEVICE_ID").unwrap_or("simulator".to_owned());
    let action = given.one("--action").unwrap_or(ACTIONS[0]);

    let mut result = ExitCode::SUCCESS;
    for file in expand(&given.positional) {
        let dump = if is_pattern(&file) {
            Err("no files match".to_owned())
        } else {
            load_dump(&file)
        };
        let dump = match dump {
            Ok(dump) => dump,
            Err(problem) => {
                eprintln!("{}: {problem}", masked(&file_name(&file)));
                result = ExitCode::FAILURE;
                continue;
            }
        };
        let name = masked(&dump.name);
        let mut scan = Scan::new(&dump, action, &device_id);
        if let Some(id) = &event_id {
            scan.event_id.clone_from(id);
        }
        scan.scanned_at = at.as_ref().map(|at| at.text.clone());
        let answer = match post(&server, &token, &scan).await {
            Ok(answer) => answer,
            Err(problem) => {
                // The next one couldn't be sent either.
                eprintln!("{name}: cannot reach the server: {problem}");
                return ExitCode::FAILURE;
            }
        };
        if answer.status != 200 {
            let detail = answer.body.get("detail").map(str).unwrap_or_default();
            eprintln!("{name}: HTTP {} {detail}", answer.status);
            result = ExitCode::FAILURE;
        } else if given.has("--json") {
            println!("{}", indented_json(&answer.body));
        } else {
            println!("{}", summary(&name, &answer.body));
        }
    }
    result
}

fn refuse(why: &str) -> ExitCode {
    eprintln!("{why}");
    ExitCode::from(NOT_POSSIBLE)
}

/// BambuTagScanner names a file `<tag UID>-<type>-<color>.bin`. The UID isn't shown.
fn masked(name: &str) -> String {
    const UID: usize = 8;
    match name.split_at_checked(UID) {
        Some((uid, rest))
            if uid.bytes().all(|byte| byte.is_ascii_hexdigit())
                && rest.starts_with(['-', '_', '.']) =>
        {
            format!("{}{rest}", "*".repeat(UID))
        }
        _ => name.to_owned(),
    }
}

/// The answer on one line.
fn summary(name: &str, body: &Value) -> String {
    let text = |value: &Value, otherwise: &str| match value {
        Value::Null => otherwise.to_owned(),
        value => str(value),
    };
    // An empty text counts as none.
    let or_dash = |value: &Value| match str(value).as_str() {
        "" | "None" => "-".to_owned(),
        value => value.to_owned(),
    };
    let actions: Vec<String> = body["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(or_dash)
        .collect();
    let spool = match &body["spool"]["id"] {
        Value::Null => "new spool".to_owned(),
        id => format!("spool {}", str(id)),
    };
    let note = if body["placeholder"] == true {
        " (manual placeholder)"
    } else {
        ""
    };
    format!(
        "{name}: {} | {} | {spool} | {}{note} | keys: {} | suggested: {}",
        str(&body["feedback"]),
        text(&body["product"]["display_name"], "unknown product"),
        str(&body["state"]),
        actions.join(" / "),
        or_dash(&body["suggested"]),
    )
}
