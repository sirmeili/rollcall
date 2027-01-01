//! `rc-ha check`, run as a process against a Home Assistant of the test's own.

mod support;

use std::fs;

use insta::assert_snapshot;
use rstest::rstest;
use rumqttc::mqttbytes::v4::ConnectReturnCode;
use serde_json::{Value, json};
use support::fake_home_assistant::{BROKER_PASSWORD, BROKER_USER, FakeHomeAssistant, TOKEN};
use support::saved::{SavedDatabase, settings_key};
use support::tool::{Ran, Tool};
use tempfile::TempDir;

const CONFIGS: [&str; 5] = [
    "homeassistant/sensor/rollcall/total_spools/config",
    "homeassistant/sensor/rollcall/total_open/config",
    "homeassistant/sensor/rollcall/total_sealed/config",
    "homeassistant/sensor/rollcall/in_review/config",
    "homeassistant/binary_sensor/rollcall/low_filament/config",
];

/// What the server leaves on the broker: its five entities, two printers' request sensors, and
/// their states.
fn publish_the_server_s_messages(home: &FakeHomeAssistant) {
    for topic in CONFIGS {
        home.broker.publish(topic, r#"{"name":"x"}"#, true);
    }
    for printer in [1, 2] {
        let topic = format!("homeassistant/sensor/rollcall/printer_{printer}_request/config");
        home.broker.publish(&topic, r#"{"name":"x"}"#, true);
    }
    home.broker.publish("rollcall/status", "online", true);
    home.broker.publish(
        "rollcall/totals",
        r#"{"in_review":2,"open":2,"sealed":3,"spools":5}"#,
        true,
    );
    home.broker.publish(
        "rollcall/low_stock",
        r#"{"count":1,"low":true,"products":[]}"#,
        true,
    );
    // Not the server's, so not counted.
    home.broker.publish("other/thing", "1", true);
}

/// An entity as Home Assistant's `/api/states` lists it.
fn entity(entity_id: &str, friendly_name: &str, state: &str) -> Value {
    json!({
        "entity_id": entity_id,
        "state": state,
        "attributes": {"friendly_name": friendly_name},
    })
}

/// The entities Home Assistant made from those messages.
fn the_entities() -> Vec<Value> {
    vec![
        entity("sensor.rollcall_total_spools", "RollCall Total spools", "5"),
        entity("sensor.rollcall_total_open", "RollCall Total open", "2"),
        entity("sensor.rollcall_total_sealed", "RollCall Total sealed", "3"),
        entity(
            "sensor.rollcall_items_in_review",
            "RollCall Items in review",
            "2",
        ),
        entity(
            "binary_sensor.rollcall_low_filament",
            "RollCall Low filament",
            "on",
        ),
        entity("sun.sun", "Sun", "above_horizon"),
    ]
}

/// `rc-ha` in a folder of its own, with these settings.
fn rc_ha(folder: &TempDir, settings: &[(&'static str, String)], arguments: &[&str]) -> Tool {
    let mut tool = Tool::new("rc-ha", folder.path()).arguments(arguments);
    for (name, value) in settings {
        tool = tool.set(name, value);
    }
    tool
}

/// What it printed, with the secrets it was given checked for and the folder replaced.
fn summary(ran: &Ran) -> String {
    let all = format!("{}{}", ran.stdout, ran.stderr);
    for secret in [BROKER_PASSWORD, TOKEN] {
        assert!(!all.contains(secret), "{ran:?}");
    }
    ran.summary()
}

/// A snapshot's name for the case of an `rstest` that is running.
fn case() -> String {
    let test = std::thread::current().name().unwrap().to_owned();
    let (function, case) = test.rsplit_once("::").unwrap();
    let function = function.rsplit("::").next().unwrap();
    format!("{function}__{case}")
}

#[test]
fn help_and_mistakes_in_the_options_are_shown_as_before() {
    let folder = tempfile::tempdir().unwrap();
    let run = |arguments: &[&str]| rc_ha(&folder, &[], arguments).run().summary();

    assert_snapshot!("help", run(&["--help"]));
    assert_snapshot!("check_help", run(&["check", "--help"]));
    assert_snapshot!("no_command", run(&[]));
    assert_snapshot!("another_command", run(&["fix"]));
    assert_snapshot!("not_a_number", run(&["check", "--seconds", "soon"]));
    assert_snapshot!("an_unknown_option", run(&["check", "--all"]));
    // As argparse does, a shortened option is taken.
    let shortened = rc_ha(&folder, &[], &["check", "--sec", "0.1", "--ev"]).run();
    assert_eq!(shortened.code, 1, "{shortened:?}");
}

/// An `mqtts://` broker is checked with TLS, and must have a certificate that is trusted.
#[test]
fn a_broker_with_tls_must_be_trusted() {
    let home = FakeHomeAssistant::start();
    let (url, certificate) = home.broker.with_tls();
    let folder = tempfile::tempdir().unwrap();
    let trusted = folder.path().join("trusted.pem");
    fs::write(&trusted, certificate).unwrap();
    let mut settings = home.broker.settings();
    settings[0].1 = url;
    let check = |more: &[(&'static str, String)]| {
        let mut settings = settings.clone();
        settings.extend_from_slice(more);
        let ran = rc_ha(&folder, &settings, &["check", "--seconds", "0.3"]).run();
        let broker = ran.stdout.lines().find(|it| it.starts_with("Broker:"));
        broker.unwrap_or_default().to_owned()
    };

    let not_trusted = check(&[]);
    let trusted = check(&[("SSL_CERT_FILE", trusted.display().to_string())]);

    assert_eq!(not_trusted, "Broker: unreachable  <-- problem");
    assert_eq!(trusted, "Broker: connected");
    let clients = home.broker.clients();
    let [client] = &clients[..] else {
        panic!("{clients:?}")
    };
    assert_eq!(client.user.as_deref(), Some(BROKER_USER));
}

/// As before, a wait too long to count is no limit at all.
#[rstest]
#[case::infinite("inf")]
#[case::not_a_number("nan")]
#[case::past_the_clock("1e19")]
#[case::far_past_the_clock("1e20")]
#[tokio::test]
async fn a_wait_too_long_to_count_has_no_end(#[case] seconds: &str) {
    let home = FakeHomeAssistant::start();
    let folder = tempfile::tempdir().unwrap();

    let tool = rc_ha(&folder, &home.settings(), &["check", "--seconds", seconds]);
    let mut running = tool.killed_on_purpose().start();

    home.broker.wait_for_subscriptions(0, 4).await;
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert!(running.is_running());
}

#[test]
fn a_link_that_works_passes_every_check() {
    let home = FakeHomeAssistant::start();
    publish_the_server_s_messages(&home);
    home.api.set_states(json!(the_entities()));
    let folder = tempfile::tempdir().unwrap();

    let ran = rc_ha(&folder, &home.settings(), &["check", "--seconds", "0.5"]).run();

    assert_snapshot!(summary(&ran));
    let [client] = &home.broker.clients()[..] else {
        panic!("not one connection")
    };
    let id = client.id.strip_prefix("rollcall-check-").unwrap();
    assert_eq!(id.len(), 8, "{}", client.id);
    assert!(id.chars().all(|it| it.is_ascii_hexdigit()), "{}", client.id);
    assert_eq!(
        (client.user.as_deref(), client.password.as_deref()),
        (Some(BROKER_USER), Some(BROKER_PASSWORD))
    );
    assert_eq!(client.will, None);
    assert!(client.left_cleanly);
    assert_eq!(
        client.filters,
        [
            "homeassistant/+/rollcall/+/config",
            "rollcall/status",
            "rollcall/totals",
            "rollcall/low_stock",
        ]
    );
    // It only reads: nothing is published or fired.
    assert_eq!(home.broker.sent(), []);
    let requests = home.api.requests();
    let asked: Vec<_> = requests
        .iter()
        .map(|it| (it.method.as_str(), it.path.as_str()))
        .collect();
    assert_eq!(asked, [("GET", "/api/"), ("GET", "/api/states")]);
    let bearer = format!("Bearer {TOKEN}");
    assert!(
        requests
            .iter()
            .all(|it| it.authorization.as_deref() == Some(bearer.as_str()))
    );
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn it_fires_one_test_event_when_asked() {
    let home = FakeHomeAssistant::start();
    publish_the_server_s_messages(&home);
    home.api.set_states(json!(the_entities()));
    let folder = tempfile::tempdir().unwrap();

    let ran = rc_ha(
        &folder,
        &home.settings(),
        &["check", "--event", "--seconds", "0.5"],
    )
    .run();

    assert_eq!(ran.code, 0, "{ran:?}");
    assert!(
        ran.stdout
            .contains("Event: rollcall_check fired (see Developer tools > Events)\n"),
        "{ran:?}"
    );
    let events = home.api.events();
    let [event] = &events[..] else {
        panic!("not one event: {events:?}")
    };
    assert_eq!(event.path, "/api/events/rollcall_check");
    assert_eq!(event.json(), json!({"source": "rc-ha check"}));
}

#[test]
fn an_event_that_cannot_be_fired_is_a_problem() {
    let home = FakeHomeAssistant::start();
    publish_the_server_s_messages(&home);
    home.api.set_states(json!(the_entities()));
    home.api.answer_events(&[500]);
    let folder = tempfile::tempdir().unwrap();

    let ran = rc_ha(
        &folder,
        &home.settings(),
        &["check", "--event", "--seconds", "0.5"],
    )
    .run();

    assert_snapshot!(summary(&ran));
}

#[test]
fn what_differs_is_marked_as_a_problem() {
    let home = FakeHomeAssistant::start();
    // A missing entity, an old one still retained, and an old node's message.
    for topic in &CONFIGS[1..] {
        home.broker.publish(topic, "{}", true);
    }
    home.broker.publish(
        "homeassistant/sensor/rollcall/total_used/config",
        "{}",
        true,
    );
    home.broker.publish(
        "homeassistant/sensor/filament_tracker/total_spools/config",
        "{}",
        true,
    );
    home.broker.publish("rollcall/status", "online", true);
    home.broker.publish(
        "rollcall/totals",
        r#"{"open":2,"sealed":3,"spools":5}"#,
        true,
    );
    home.broker
        .publish("rollcall/low_stock", r#"{"count":2,"low":false}"#, true);
    home.api.set_states(json!([
        // Renamed in Home Assistant, but found by its ID.
        entity("sensor.rollcall_total_spools", "Spools", "5.0"),
        entity("sensor.rollcall_total_open", "RollCall Total open", "3"),
        // Its ID changed, but found by its name.
        entity("sensor.sealed", "RollCall Total sealed", "3"),
        {"entity_id": "binary_sensor.rollcall_low_filament", "state": "off"},
    ]));
    let folder = tempfile::tempdir().unwrap();

    let ran = rc_ha(&folder, &home.settings(), &["check", "--seconds", "0.5"]).run();

    assert_snapshot!(summary(&ran));
}

#[test]
fn entities_of_a_server_that_is_offline_should_be_unavailable() {
    let home = FakeHomeAssistant::start();
    publish_the_server_s_messages(&home);
    home.broker.publish("rollcall/status", "offline", true);
    let mut entities = the_entities();
    entities[0] = entity(
        "sensor.rollcall_total_spools",
        "RollCall Total spools",
        "unavailable",
    );
    home.api.set_states(json!(entities));
    let folder = tempfile::tempdir().unwrap();

    let ran = rc_ha(&folder, &home.settings(), &["check", "--seconds", "0.5"]).run();

    assert_snapshot!(summary(&ran));
}

#[test]
fn a_broker_with_nothing_published_is_a_problem() {
    let home = FakeHomeAssistant::start();
    let folder = tempfile::tempdir().unwrap();

    let ran = rc_ha(&folder, &home.settings(), &["check", "--seconds", "0.3"]).run();

    assert_snapshot!(summary(&ran));
}

#[test]
fn with_nothing_set_it_checks_nothing() {
    let folder = tempfile::tempdir().unwrap();

    let ran = rc_ha(&folder, &[], &["check", "--seconds", "0.1", "--event"]).run();

    assert_snapshot!(summary(&ran));
}

/// What went wrong, and only that.
#[rstest]
#[case::the_broker_refuses_the_password(&[ConnectReturnCode::BadUserNamePassword], "", 0, "")]
#[case::the_broker_refuses_the_user(&[ConnectReturnCode::NotAuthorized], "", 0, "")]
#[case::the_broker_refuses_the_client(&[ConnectReturnCode::BadClientId], "", 0, "")]
#[case::the_broker_is_not_there(&[], "no broker", 0, "")]
#[case::home_assistant_refuses_the_token(&[], "wrong token", 0, "")]
#[case::home_assistant_is_not_there(&[], "no home assistant", 0, "")]
#[case::home_assistant_fails(&[], "/api/", 500, "{}")]
#[case::the_states_fail(&[], "/api/states", 500, "{}")]
#[case::the_states_are_not_json(&[], "/api/states", 200, "<html>")]
#[case::the_states_are_not_a_list(&[], "/api/states", 200, r#"{"a": 1}"#)]
fn a_problem_is_named(
    #[case] logins: &[ConnectReturnCode],
    #[case] change: &str,
    #[case] status: u16,
    #[case] body: &str,
) {
    let home = FakeHomeAssistant::start();
    publish_the_server_s_messages(&home);
    home.api.set_states(json!(the_entities()));
    home.broker.answer_logins(logins);
    let mut settings = home.settings();
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nowhere = closed.local_addr().unwrap().port();
    drop(closed);
    let set = |settings: &mut Vec<(&'static str, String)>, name: &str, value: String| {
        settings.iter_mut().find(|it| it.0 == name).unwrap().1 = value;
    };
    match change {
        "" => {}
        "no broker" => set(
            &mut settings,
            "MQTT_URL",
            format!("mqtt://127.0.0.1:{nowhere}"),
        ),
        "wrong token" => set(&mut settings, "HA_TOKEN", "not-the-token".to_owned()),
        "no home assistant" => set(
            &mut settings,
            "HA_URL",
            format!("http://127.0.0.1:{nowhere}"),
        ),
        path => home.api.answer(path, status, &[], body),
    }
    let folder = tempfile::tempdir().unwrap();

    let ran = rc_ha(&folder, &settings, &["check", "--seconds", "0.3"]).run();

    assert_snapshot!(
        case(),
        summary(&ran).replace(&nowhere.to_string(), "[port]")
    );
}

#[test]
fn it_reads_the_settings_from_the_env_file() {
    let home = FakeHomeAssistant::start();
    publish_the_server_s_messages(&home);
    home.api.set_states(json!(the_entities()));
    let folder = tempfile::tempdir().unwrap();
    let lines: Vec<String> = home
        .settings()
        .iter()
        .map(|(name, value)| format!("{name}={value}\n"))
        .collect();
    fs::write(folder.path().join(".env"), lines.concat()).unwrap();

    let ran = rc_ha(&folder, &[], &["check", "--seconds", "0.3"]).run();

    assert_eq!(ran.code, 0, "{ran:?}");
    assert!(
        ran.stdout
            .starts_with("Settings: 0 saved in the app, 5 from .env, 1 default (server database not found: .env only)\n"),
        "{ran:?}"
    );
}

#[tokio::test]
async fn a_value_saved_in_the_app_wins_over_the_environment() {
    let home = FakeHomeAssistant::start();
    publish_the_server_s_messages(&home);
    home.api.set_states(json!(the_entities()));
    let database = SavedDatabase::new();
    database
        .sql(&format!(
            "INSERT INTO setting (key, value, secret, updated_at) VALUES
             ('mqtt_url', '{}', 0, '2026-11-01 08:00:00.000000'),
             ('ha_url', '{}', 0, '2026-11-01 08:00:00.000000')",
            home.broker.url(),
            home.api.url
        ))
        .await;
    database.save_secret("mqtt_password", BROKER_PASSWORD).await;
    database.save_secret("ha_token", TOKEN).await;
    // What the environment says is wrong, and doesn't count.
    let run = |key: &str| {
        database
            .tool("rc-ha")
            .arguments(&["check", "--seconds", "0.3"])
            .set("MQTT_URL", "mqtt://127.0.0.1:1")
            .set("MQTT_USER", BROKER_USER)
            .set("MQTT_PASSWORD", "wrong-password")
            .set("HA_URL", "http://127.0.0.1:1")
            .set("HA_TOKEN", "wrong-token")
            .set("SETTINGS_KEY", key)
            .run()
    };

    let ran = run(&settings_key());

    assert_snapshot!("with_the_key", summary(&ran));
    // Without the key, the saved secrets can't be read, so none is used.
    let ran = run("");
    assert_snapshot!("without_the_key", summary(&ran));
    assert!(!ran.stdout.contains("wrong-"), "{ran:?}");
}

#[tokio::test]
async fn a_setting_turned_off_in_the_app_is_off() {
    let home = FakeHomeAssistant::start();
    let database = SavedDatabase::new();
    database
        .sql(
            "INSERT INTO setting (key, value, secret, updated_at) VALUES
             ('mqtt_url', '', 0, '2026-11-01 08:00:00.000000'),
             ('ha_url', '', 0, '2026-11-01 08:00:00.000000')",
        )
        .await;
    let mut tool = database
        .tool("rc-ha")
        .arguments(&["check", "--seconds", "0.1"]);
    for (name, value) in home.settings() {
        tool = tool.set(name, &value);
    }

    let ran = tool.run();

    assert_snapshot!(summary(&ran));
    assert!(home.broker.clients().is_empty());
    assert!(home.api.requests().is_empty());
}
