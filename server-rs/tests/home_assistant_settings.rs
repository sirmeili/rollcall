//! The Home Assistant settings, `/api/v1/settings/home-assistant` (ADR-0007), and their Test
//! button. The other groups are in settings.rs, and who may do this in writing.rs.

mod support;

use std::time::Duration;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use rstest::rstest;
use rumqttc::mqttbytes::v4::ConnectReturnCode;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::fake_home_assistant::{
    BROKER_PASSWORD, BROKER_USER, FakeHaApi, FakeHaBroker, FakeHomeAssistant, TOKEN, borrowed,
};
use support::program::ADMIN_TOKEN;
use support::server::Server;
use tokio::time::sleep;

const GROUP: &str = "/api/v1/settings/home-assistant";
const TEST: &str = "/api/v1/settings/home-assistant/test";

async fn read(server: &Server) -> Answer {
    send(server.get(GROUP).bearer_auth(ADMIN_TOKEN)).await
}

async fn put(server: &Server, body: &Value) -> Answer {
    let request = server.request(Method::PUT, GROUP);
    send(request.bearer_auth(ADMIN_TOKEN).json(body)).await
}

async fn test(server: &Server, body: &Value) -> Answer {
    let request = server.request(Method::POST, TEST);
    send(request.bearer_auth(ADMIN_TOKEN).json(body)).await
}

async fn reset(server: &Server, key: &str) -> Answer {
    let request = server.request(Method::DELETE, &format!("{GROUP}/{key}"));
    send(request.bearer_auth(ADMIN_TOKEN)).await
}

/// Each setting's value, where it comes from, and whether the environment sets it.
fn shown(answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{}", answer.text);
    let mut said = String::new();
    for setting in answer.json()["settings"].as_array().unwrap() {
        let value = match (&setting["value"], setting["set"] == true) {
            (Value::Null, true) => "set".to_owned(),
            (Value::Null, false) => "-".to_owned(),
            (value, _) => value.to_string(),
        };
        let (key, source) = (&setting["key"], &setting["source"]);
        said += &format!("{key}: {value} {source} {}\n", setting["has_env"]);
    }
    said
}

/// A snapshot's name for the case of an `rstest` that is running.
fn case() -> String {
    let test = std::thread::current().name().unwrap().to_owned();
    let (function, case) = test.rsplit_once("::").unwrap();
    let function = function.rsplit("::").next().unwrap();
    format!("{function}__{case}")
}

#[tokio::test]
async fn a_new_server_shows_the_defaults() {
    let server = Server::start();
    let answer = read(&server).await;
    assert_eq!(answer.status, 200);
    assert_json_snapshot!(answer.json());
}

/// The environment's values are the starting ones, tidied as a saved one is. Secrets are never
/// shown.
#[tokio::test]
async fn settings_start_as_the_environment_has_them() {
    let server = Server::start_with(&[
        ("MQTT_URL", " mqtt://Broker.local:1884/ "),
        ("MQTT_USER", " ha "),
        ("MQTT_PASSWORD", " broker secret "),
        ("HA_DISCOVERY_PREFIX", "my/ha"),
        ("HA_URL", " http://ha.local:8123/ "),
        ("HA_TOKEN", " the-ha-token "),
    ]);

    let answer = read(&server).await;

    assert_snapshot!(shown(&answer));
    for secret in ["broker secret", "the-ha-token"] {
        assert!(!answer.text.contains(secret), "{}", answer.text);
    }
}

#[tokio::test]
async fn an_empty_value_in_the_environment_is_none() {
    let server = Server::start_with(&[
        ("MQTT_URL", " "),
        ("MQTT_USER", " "),
        ("MQTT_PASSWORD", ""),
        ("HA_URL", " "),
        ("HA_TOKEN", " "),
    ]);
    assert_snapshot!(shown(&read(&server).await));
}

/// The settings key is needed only to open a saved secret.
#[tokio::test]
async fn the_settings_are_shown_without_the_settings_key() {
    let server = Server::start_with(&[("MQTT_URL", "mqtt://ha.local"), ("HA_TOKEN", "hunter2")]);
    let saved = put(&server, &json!({"values": {"mqtt_user": "rollcall"}})).await;
    assert_eq!(saved.status, 200, "{}", saved.text);

    std::fs::remove_file(server.program.folder.path().join("settings.key")).unwrap();

    assert_snapshot!(shown(&read(&server).await));
}

#[tokio::test]
async fn a_saved_value_wins_and_a_secret_is_never_shown() {
    let server = Server::start_with(&[("HA_URL", "http://env.local:8123")]);

    let values = json!({"ha_url": " http://app.local:8123/ ", "ha_token": TOKEN,
                        "mqtt_password": "pw", "ha_discovery_prefix": "a/b-c/d_e/f"});
    let saved = put(&server, &json!({"values": values})).await;

    assert_snapshot!(shown(&saved));
    assert_eq!(saved.text, read(&server).await.text);
    assert!(!saved.text.contains(TOKEN));
    let stored = "SELECT group_concat(key || ' ' || secret || ' ' || substr(value, 1, 3), ', ')
                  FROM (SELECT * FROM setting ORDER BY key)";
    assert_snapshot!(server.value(stored).await.unwrap());
    assert!(!server.program.log().contains(TOKEN));

    let off = put(
        &server,
        &json!({"values": {"ha_url": ""}, "clear": ["ha_token"]}),
    )
    .await;
    assert_snapshot!(shown(&off));
    assert_eq!(reset(&server, "ha_url").await.status, 204);
    assert_eq!(reset(&server, "ha_url").await.status, 204);
    let back = read(&server).await.json();
    assert_eq!(back["settings"][4]["value"], "http://env.local:8123");
}

/// A value that is refused is never repeated: it could hold a password.
#[rstest]
#[case::mqtt_another_scheme("mqtt_url", "http://host")]
#[case::mqtt_no_scheme("mqtt_url", "host:1883")]
#[case::mqtt_a_login("mqtt_url", "mqtt://user:hunter2@host")]
#[case::mqtt_only_a_user("mqtt_url", "mqtt://hunter2@host")]
#[case::mqtt_no_host("mqtt_url", "mqtt://:1883")]
#[case::mqtt_a_path("mqtt_url", "mqtt://host/topic")]
#[case::mqtt_a_query("mqtt_url", "mqtt://host?x=1")]
#[case::mqtt_a_fragment("mqtt_url", "mqtt://host#x")]
#[case::mqtt_too_large_a_port("mqtt_url", "mqtt://host:99999")]
#[case::mqtt_not_a_port("mqtt_url", "mqtt://host:x")]
#[case::mqtt_half_brackets("mqtt_url", "mqtt://[::1")]
#[case::ha_another_scheme("ha_url", "ftp://ha")]
#[case::ha_no_scheme("ha_url", "homeassistant.local:8123")]
#[case::ha_a_login("ha_url", "http://me:hunter2@ha")]
#[case::ha_no_host("ha_url", "http://")]
#[case::ha_a_query("ha_url", "http://ha?x=1")]
#[case::ha_a_fragment("ha_url", "http://ha#x")]
#[case::ha_too_large_a_port("ha_url", "http://ha:99999")]
#[case::prefix_a_space("ha_discovery_prefix", "home assistant")]
#[case::prefix_a_slash_first("ha_discovery_prefix", "/homeassistant")]
#[case::prefix_five_parts("ha_discovery_prefix", "a/b/c/d/e")]
#[case::prefix_empty("ha_discovery_prefix", " ")]
#[case::too_long("mqtt_user", &"x".repeat(1025))]
#[case::mqtt_before_brackets("mqtt_url", "mqtt://a[::1]:1883")]
#[case::mqtt_after_brackets("mqtt_url", "mqtt://[::1]x")]
#[case::mqtt_brackets_before_a_login("mqtt_url", "mqtt://[::1]@host")]
#[case::ha_before_brackets("ha_url", "http://ha[::1]:8123")]
#[tokio::test]
async fn a_refused_value_names_the_setting_not_the_value(#[case] key: &str, #[case] value: &str) {
    let server = Server::start();

    let refused = put(&server, &json!({"values": {key: value}})).await;

    assert_eq!(refused.status, 422);
    assert_snapshot!(case(), refused.text);
    assert!(!refused.text.contains("hunter2"));
}

#[rstest]
#[case::mqtt_host_and_port("mqtt_url", "mqtt://10.0.0.5:1884/", "mqtt://10.0.0.5:1884/")]
#[case::mqtts("mqtt_url", "MQTTS://[fd00::5]:9000", "MQTTS://[fd00::5]:9000")]
#[case::an_empty_port("mqtt_url", "mqtt://host:", "mqtt://host:")]
#[case::an_empty_query("mqtt_url", "mqtt://host?", "mqtt://host?")]
#[case::ha_with_a_path(
    "ha_url",
    "https://ha.example.com/base//",
    "https://ha.example.com/base"
)]
#[case::ha_with_its_port("ha_url", "HTTP://HA:8123", "HTTP://HA:8123")]
#[tokio::test]
async fn a_value_is_kept_as_it_was_given(
    #[case] key: &str,
    #[case] value: &str,
    #[case] kept: &str,
) {
    let server = Server::start();
    let saved = put(&server, &json!({"values": {key: value}})).await;
    let mut settings = saved.json()["settings"]
        .as_array()
        .unwrap()
        .clone()
        .into_iter();
    let setting = settings.find(|it| it["key"] == key).unwrap();
    assert_eq!(setting["value"], kept);
}

#[rstest]
#[case::another_groups(json!({"values": {"smtp_host": "x"}}))]
#[case::clearing_another_groups(json!({"clear": ["smtp_password"]}))]
#[case::something_else(json!({"values": {"ha_url": "http://ha"}, "extra": 1}))]
#[case::too_long_a_secret(json!({"values": {"ha_token": "x".repeat(5000)}}))]
#[tokio::test]
async fn only_this_group_s_settings_are_taken(#[case] body: Value) {
    let server = Server::start();
    let refused = put(&server, &body).await;
    assert_eq!(refused.status, 422);
    assert_snapshot!(case(), refused.text);
}

#[tokio::test]
async fn only_this_group_s_settings_can_be_reset() {
    let server = Server::start();
    let answer = reset(&server, "smtp_host").await;
    assert_eq!(
        (answer.status, answer.text.as_str()),
        (404, r#"{"detail":"No such setting"}"#)
    );
}

/// The links start again only when something was saved.
#[tokio::test]
async fn a_save_that_changes_nothing_leaves_the_links_as_they_are() {
    let broker = FakeHaBroker::start();
    let settings = broker.settings();
    let server = Server::start_with(&borrowed(&settings));
    broker.wait_for_retained("rollcall/totals", |_| true).await;

    put(&server, &json!({"values": {"mqtt_password": " "}})).await;
    put(&server, &json!({"values": {}})).await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(broker.clients().len(), 1);

    let user = json!({"values": {"mqtt_user": BROKER_USER}});
    assert_eq!(put(&server, &user).await.status, 200);
    broker.wait_for_clients(2).await;
    assert!(broker.clients()[0].left_cleanly);
}

// --- Test ----------------------------------------------------------------------------------------

fn entered(home: &FakeHomeAssistant) -> Value {
    json!({"values": {
        "mqtt_url": home.broker.url(), "mqtt_user": BROKER_USER, "mqtt_password": BROKER_PASSWORD,
        "ha_url": home.api.url, "ha_token": TOKEN,
    }})
}

#[tokio::test]
async fn the_test_tries_the_values_entered_and_saves_nothing() {
    let home = FakeHomeAssistant::start();
    let server = Server::start();

    let tried = test(&server, &entered(&home)).await;

    assert_eq!(
        tried.summary().lines().next().unwrap(),
        r#"200 {"mqtt":"ok","events":"ok"}"#
    );
    let [client] = &home.broker.clients()[..] else {
        panic!("{:?}", home.broker.clients())
    };
    assert!(client.id.starts_with("rollcall-test-"), "{}", client.id);
    assert_eq!(client.will, None);
    assert!(client.left_cleanly);
    let [request] = &home.api.requests()[..] else {
        panic!("{:?}", home.api.requests())
    };
    assert_eq!(
        (request.method.as_str(), request.path.as_str()),
        ("GET", "/api/")
    );
    assert_eq!(
        request.authorization.as_deref(),
        Some(&*format!("Bearer {TOKEN}"))
    );
    assert_eq!(server.count("SELECT count(*) FROM setting").await, 0);
    assert!(home.broker.retained().is_empty());
}

/// Home Assistant is given 10 seconds for each part of its answer, not for all of it.
#[tokio::test]
async fn the_test_waits_for_a_slow_answer_that_keeps_coming() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request).unwrap();
        let body = r#"{"message": "API running."}"#;
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).unwrap();
        for part in body.as_bytes().chunks(body.len().div_ceil(4)) {
            std::thread::sleep(Duration::from_secs(3));
            stream.write_all(part).unwrap();
        }
    });
    let server = Server::start();

    let body = json!({"values": {"ha_url": url, "ha_token": TOKEN}});
    let tried = test(&server, &body).await;

    assert_eq!(tried.text, r#"{"mqtt":"off","events":"ok"}"#);
}

#[tokio::test]
async fn the_test_with_nothing_set_tries_nothing() {
    let server = Server::start();
    let tried = test(&server, &json!({})).await;
    assert_eq!(tried.text, r#"{"mqtt":"off","events":"off"}"#);
}

#[tokio::test]
async fn the_test_says_what_went_wrong_and_only_that() {
    let home = FakeHomeAssistant::start();
    let server = Server::start();
    let mut said = String::new();
    let mut try_with = async |what: &str, values: Value| {
        let mut body = entered(&home);
        for (key, value) in values.as_object().unwrap() {
            body["values"][key] = value.clone();
        }
        let tried = test(&server, &body).await;
        said += &format!("{what}: {}\n", tried.text);
    };

    try_with("a wrong password", json!({"mqtt_password": "hunter2"})).await;
    home.broker
        .answer_logins(&[ConnectReturnCode::BadUserNamePassword]);
    try_with("a bad user name", json!({})).await;
    home.broker.answer_logins(&[ConnectReturnCode::BadClientId]);
    try_with("another refusal", json!({})).await;
    try_with("nothing there", json!({"mqtt_url": "mqtt://127.0.0.1:1"})).await;
    try_with("a wrong token", json!({"ha_token": "hunter2"})).await;
    try_with(
        "no Home Assistant there",
        json!({"ha_url": "http://127.0.0.1:1"}),
    )
    .await;
    home.api.answer("/api/", 500, &[], "");
    try_with("an error", json!({})).await;
    let elsewhere = format!("{}/elsewhere", home.api.url);
    home.api
        .answer("/api/", 302, &[("Location", &elsewhere)], "");
    try_with("a redirect", json!({})).await;

    assert_snapshot!(said);
    let paths = home.api.requests().into_iter().map(|it| it.path);
    assert!(
        paths.clone().all(|it| it == "/api/"),
        "{:?}",
        paths.collect::<Vec<_>>()
    );
    assert!(!server.program.log().contains("hunter2"));
}

#[tokio::test]
async fn the_test_uses_a_saved_secret_unless_it_is_left_out() {
    let api = FakeHaApi::start();
    let settings = api.settings();
    let server = Server::start_with(&borrowed(&settings));

    let blank = test(&server, &json!({"values": {"ha_token": ""}})).await;
    let left_out = test(&server, &json!({"clear": ["ha_token"]})).await;
    let other = test(
        &server,
        &json!({"values": {"ha_url": "http://127.0.0.1:1"}}),
    )
    .await;

    assert_eq!(blank.text, r#"{"mqtt":"off","events":"ok"}"#);
    assert_eq!(left_out.text, r#"{"mqtt":"off","events":"off"}"#);
    assert_eq!(other.text, r#"{"mqtt":"off","events":"unreachable"}"#);
}

#[rstest]
#[case::a_bad_value(json!({"values": {"ha_url": "ftp://x"}}))]
#[case::another_groups_value(json!({"values": {"smtp_host": "x"}}))]
#[case::clearing_another_groups(json!({"clear": ["smtp_password"]}))]
#[case::both(json!({"values": {"mqtt_url": "x", "tz": "UTC"}, "clear": ["nope"]}))]
#[case::something_else(json!({"other": 1}))]
#[tokio::test]
async fn the_test_refuses_what_a_save_would(#[case] body: Value) {
    let server = Server::start();
    let refused = test(&server, &body).await;
    assert_eq!(refused.status, 422);
    assert_snapshot!(case(), refused.text);
}
