//! The image from start to stop, in deploy/test/compose.yaml: first-start setup, the scan
//! simulator, Home Assistant's totals on the broker, a backup, a restart that keeps the data, and
//! a clean stop.
//!
//! It is only run on request (README.md, Tests of the image). ROLLCALL_IMAGE is the image, and
//! ROLLCALL_EXPECTED_VERSION the version it was built to report.

mod support;

use std::time::Duration;

use reqwest::Method;
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, QoS};
use serde_json::{Value, json};
use support::answer::send;
use support::compose::{Stack, given, host};
use tokio::time::timeout;

const SERVICE: &str = "rollcall";
const PORT: u16 = 18000;
const BROKER_PORT: u16 = 21883;
const PASSWORD: &str = "correct horse battery";
const DUMP: &str = "/tmp/spool.bin";

/// Wait for the totals that Home Assistant reads to be these.
async fn totals_are(expected: &Value) {
    let mut options = MqttOptions::new("image-test", host(), BROKER_PORT);
    options.set_keep_alive(Duration::from_secs(5));
    let (client, mut events) = AsyncClient::new(options, 10);
    let topic = "rollcall/totals";
    client.subscribe(topic, QoS::AtLeastOnce).await.unwrap();
    let mut latest = Value::Null;
    let waiting = async {
        loop {
            if let Event::Incoming(Incoming::Publish(message)) = events.poll().await.unwrap() {
                latest = serde_json::from_slice(&message.payload).unwrap();
                let expected = expected.as_object().unwrap();
                if expected.iter().all(|(name, count)| latest[name] == *count) {
                    return;
                }
            }
        }
    };
    let result = timeout(Duration::from_secs(15), waiting).await;
    assert!(result.is_ok(), "{latest} is not {expected}");
}

#[tokio::test]
#[ignore = "it runs the image in Docker"]
async fn the_image_works_from_start_to_stop() {
    let image = given("ROLLCALL_IMAGE", "rollcall:test");
    let settings = vec![
        ("ROLLCALL_IMAGE", image),
        ("TEST_PORT", PORT.to_string()),
        ("TEST_BROKER_PORT", BROKER_PORT.to_string()),
    ];
    let stack = Stack::new("test/compose.yaml", "rollcall-test", PORT, settings);
    stack.up(SERVICE).await;

    let health = send(stack.get("/health")).await.json();
    assert_eq!(health["status"], "ok");
    assert_eq!(health["version"], given("ROLLCALL_EXPECTED_VERSION", "dev"));
    let page = reqwest::get(stack.address()).await.unwrap();
    assert!(page.text().await.unwrap().contains("<title>RollCall"));
    // The check in the image itself, which Docker runs.
    stack.run(SERVICE, &["rollcall", "healthcheck"]);

    let frank = stack.set_up(SERVICE, PASSWORD).await;
    let me = stack.read(&frank, "/auth/me").await;
    assert_eq!(me["time_zone"], "America/Chicago");
    assert_eq!(send(stack.get("/setup")).await.json()["open"], false);

    // A scanner, and the simulator that takes one spool through its life.
    let scanner = json!({"id": "compose-sim", "name": "Compose test"});
    let scanner = stack.ask(&frank, Method::POST, "/devices", scanner).await;
    let token = format!("RC_TOKEN={}", scanner["token"].as_str().unwrap());
    let simulate = |arguments: &[&str]| {
        let as_scanner = ["exec", "-T", "--env", &token, "--env"];
        let tool = ["RC_DEVICE_ID=compose-sim", SERVICE, "rc-sim"];
        stack.compose(&[&as_scanner[..], &tool, arguments].concat())
    };
    simulate(&["generate", DUMP]);
    for (action, totals) in [
        ("received", json!({"spools": 1, "sealed": 1, "open": 0})),
        ("opened", json!({"spools": 1, "sealed": 0, "open": 1})),
        ("empty", json!({"sealed": 0, "open": 0})),
    ] {
        let said = simulate(&["scan", DUMP, "--action", action]);
        assert!(said.contains("spool.bin: ok"), "{said}");
        totals_are(&totals).await;
    }

    let said = stack.run(SERVICE, &["rc-admin", "backup"]);
    assert!(
        said.contains("backup written: /backups/rollcall-"),
        "{said}"
    );

    // A restart keeps the data, and doesn't open setup again.
    stack.compose(&["restart", SERVICE]);
    stack.up(SERVICE).await;
    assert_eq!(stack.setup_codes(SERVICE).len(), 1);
    assert_eq!(send(stack.get("/setup")).await.json()["open"], false);
    let spools = stack.read(&frank, "/spools").await;
    assert_eq!(spools["total"], 1);
    assert_eq!(spools["items"][0]["state"], "empty");

    stack.compose(&["stop", SERVICE]);
    assert_eq!(stack.inspect(SERVICE, "{{.State.ExitCode}}"), "0");
    let log = stack.logs(SERVICE);
    assert!(log.trim_end().ends_with("rollcall: stopped"), "{log}");
}
