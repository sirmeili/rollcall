//! What Home Assistant reads (ADR-0009): entities over MQTT, kept in step with the database, and
//! events fired through its REST API. The server looks at the database every 5 seconds, so these
//! tests wait for that, and it doesn't matter which part of the server made a change.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use nix::sys::signal::Signal;
use reqwest::Method;
use rumqttc::mqttbytes::v4::ConnectReturnCode;
use serde_json::{Value, json};
use support::answer::send;
use support::fake_home_assistant::{
    BROKER_PASSWORD, BROKER_USER, FakeHaApi, FakeHaBroker, Sent, TOKEN, borrowed,
};
use support::server::Server;
use support::shelf::{SPOOLS, Shelf, done, same_tag};
use support::waiting::wait_until;

const STATUS: &str = "rollcall/status";
const TOTALS: &str = "rollcall/totals";
const LOW_STOCK: &str = "rollcall/low_stock";
const PUBLIC_URL: &str = "https://rollcall.example.com";

fn start(broker: &FakeHaBroker, more: &[(&'static str, &str)]) -> Server {
    let settings = broker.settings();
    let mut settings = borrowed(&settings);
    settings.extend(more);
    Server::start_with(&settings)
}

/// Stock, things to review, and a printer printing a job of a request.
async fn seed(server: &Server) {
    server.sql(include_str!("seeds/stock.sql")).await;
    server
        .sql(
            "INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged)
             VALUES ('0123456789abcdef0123456789abcdef', 7, 'opened', 'ui',
                     '2026-11-01 08:00:00.000000', '2026-11-01 08:00:00.000000', 1);
             INSERT INTO tag (uid, first_seen_at) VALUES ('0A0B0C0D', '2026-11-01 08:00:00.000000');
             INSERT INTO shopping_list_item (product_id, on_order) VALUES (1, 2);
             INSERT INTO print_request (id, requester_id, title, notes, quantity, priority, status,
                                        job_count, created_at, updated_at)
             VALUES (12, 90, 'Lithophane \"lamp\" shade', '', 1, 'urgent', 'printing', 3,
                     '2026-11-01 08:00:00.000000', '2026-11-01 08:00:00.000000');
             INSERT INTO print_job (id, printer_id, printer_name, task_id, started_at, result)
             VALUES (1, 1, 'P1S', 't1', '2026-11-29 08:00:00.000000', 'finished'),
                    (2, 1, 'P1S', 't2', '2026-11-29 09:00:00.000000', NULL);
             INSERT INTO request_print_job (print_job_id, request_id, attempt)
             VALUES (1, 12, 1), (2, 12, 1);",
        )
        .await;
}

fn is_ready(retained: &std::collections::BTreeMap<String, String>) -> bool {
    let request = retained.get("rollcall/printer/1/request");
    retained
        .get(TOTALS)
        .is_some_and(|totals| totals.contains(r#""spools":5"#))
        && request.is_some_and(|request| request.contains("lamp"))
        && retained.contains_key("rollcall/printer/2/request")
}

/// Every message on the broker, one to a line, for a snapshot.
fn listed(retained: &std::collections::BTreeMap<String, String>) -> String {
    let lines = retained
        .iter()
        .map(|(topic, payload)| format!("{topic}\n    {payload}"));
    lines.collect::<Vec<_>>().join("\n")
}

#[tokio::test]
async fn every_entity_is_published_retained_for_home_assistant() {
    let broker = FakeHaBroker::start();
    let server = start(&broker, &[("PUBLIC_URL", PUBLIC_URL)]);
    seed(&server).await;

    wait_until("the stock", || is_ready(&broker.retained())).await;

    assert_snapshot!(listed(&broker.retained()));
    let sent = broker.sent();
    assert!(sent.iter().all(|it| it.qos == 1 && it.retain), "{sent:?}");
    let online = Sent {
        topic: STATUS.to_owned(),
        payload: "online".to_owned(),
        qos: 1,
        retain: true,
    };
    assert_eq!(sent[0], online);
    // Home Assistant learns of an entity before its state.
    let first = |topic: &str| sent.iter().position(|it| it.topic == topic).unwrap();
    let config = "homeassistant/sensor/rollcall/printer_1_request/config";
    assert!(first(config) < first("rollcall/printer/1/request"));
    let config = "homeassistant/sensor/rollcall/total_spools/config";
    assert!(first(config) < first(TOTALS));

    let [client] = &broker.clients()[..] else {
        panic!("{:?}", broker.clients())
    };
    let id = client.id.strip_prefix("rollcall-").unwrap();
    assert!(
        id.len() == 8 && id.bytes().all(|it| it.is_ascii_hexdigit()),
        "{id}"
    );
    assert_eq!(client.user.as_deref(), Some(BROKER_USER));
    assert_eq!(client.password.as_deref(), Some(BROKER_PASSWORD));
    assert_eq!(client.keep_alive, 60);
    let offline = Sent {
        payload: "offline".to_owned(),
        ..online
    };
    assert_eq!(client.will, Some(offline));
    assert_eq!(
        client.filters,
        [
            "homeassistant/status",
            "homeassistant/+/rollcall/+/config",
            "rollcall/#",
            "homeassistant/+/filament_tracker/+/config",
            "filament_tracker/#",
        ]
    );
    let log = server.program.log();
    for secret in [BROKER_PASSWORD, BROKER_USER] {
        assert!(!log.contains(secret), "{log}");
    }
}

/// The settings key is needed only to open a saved secret, so the entities are still published
/// when someone has taken its file away.
#[tokio::test]
async fn the_entities_are_published_without_the_settings_key() {
    let broker = FakeHaBroker::start();
    let server = start(&broker, &[]);
    server.sql(include_str!("seeds/stock.sql")).await;
    broker
        .wait_for_retained(TOTALS, |it| it.contains(r#""spools":5"#))
        .await;

    std::fs::remove_file(server.program.folder.path().join("settings.key")).unwrap();
    let sealed = "INSERT INTO spool (product_id, state, created_at)
                  VALUES (2, 'sealed', '2026-11-07 09:00:00.000000')";
    server.sql(sealed).await;

    broker
        .wait_for_retained(TOTALS, |it| it.contains(r#""spools":6"#))
        .await;
}

#[tokio::test]
async fn a_change_publishes_only_what_it_changed() {
    let broker = FakeHaBroker::start();
    let server = start(&broker, &[("HA_DISCOVERY_PREFIX", "my/ha")]);
    server.sql(include_str!("seeds/stock.sql")).await;
    broker
        .wait_for_retained(TOTALS, |it| it.contains(r#""spools":5"#))
        .await;
    // The last of what that look at the database found.
    let last = "rollcall/printer/2/request";
    broker.wait_for_retained(last, |_| true).await;
    let before = broker.sent().len();

    let sealed = "INSERT INTO spool (product_id, state, created_at)
                  VALUES (2, 'sealed', '2026-11-07 09:00:00.000000')";
    server.sql(sealed).await;
    broker
        .wait_for_retained(TOTALS, |it| it.contains(r#""spools":6"#))
        .await;
    server
        .sql("UPDATE product SET low_stock_threshold = 0 WHERE id = 1")
        .await;
    broker
        .wait_for_retained(LOW_STOCK, |it| it.contains(r#""count":0"#))
        .await;

    let changed: Vec<String> = broker.sent()[before..]
        .iter()
        .map(|it| it.payload.clone())
        .collect();
    assert_snapshot!(changed.join("\n"));
    let topics: Vec<String> = broker.sent()[before..]
        .iter()
        .map(|it| it.topic.clone())
        .collect();
    assert_eq!(topics, [TOTALS, LOW_STOCK]);
    let configs: Vec<String> = broker
        .retained()
        .into_keys()
        .filter(|it| it.ends_with("/config"))
        .collect();
    assert!(
        configs.iter().all(|it| it.starts_with("my/ha/")),
        "{configs:?}"
    );
}

/// Home Assistant forgets the entities when it restarts. It says so on its status topic.
#[tokio::test]
async fn everything_is_published_again_when_home_assistant_restarts() {
    let broker = FakeHaBroker::start();
    let _server = start(&broker, &[]);
    broker.wait_for_retained(TOTALS, |_| true).await;
    let before = broker.sent().len();

    broker.publish("homeassistant/status", "offline", false);
    broker.publish("homeassistant/status", "online", false);
    wait_until("everything again", || {
        broker.sent()[before..]
            .iter()
            .any(|it| it.topic == LOW_STOCK)
    })
    .await;

    let again: Vec<String> = broker.sent()[before..]
        .iter()
        .map(|it| it.topic.clone())
        .collect();
    assert_eq!(again.first().map(String::as_str), Some(STATUS));
    assert_eq!(again.iter().filter(|it| *it == TOTALS).count(), 1);
    assert_eq!(again.len(), 8, "{again:?}");
}

/// Entities of earlier versions, also from before the rename, go from Home Assistant.
#[tokio::test]
async fn retained_messages_that_are_no_longer_published_are_cleared() {
    let broker = FakeHaBroker::start();
    let old = [
        "homeassistant/sensor/rollcall/product_1_sealed/config",
        "rollcall/product/1",
        "homeassistant/sensor/filament_tracker/total_spools/config",
        "homeassistant/binary_sensor/filament_tracker/low_filament/config",
        "filament_tracker/status",
        "filament_tracker/totals",
    ];
    for topic in old {
        broker.publish(topic, "{}", true);
    }
    let others = [
        "homeassistant/sensor/other_app/x/config",
        "homeassistant/sensor/filament_tracker/x/state",
        "other/rollcall/x",
    ];
    for topic in others {
        broker.publish(topic, "theirs", true);
    }
    let _server = start(&broker, &[]);

    let cleared = || {
        old.iter()
            .all(|topic| !broker.retained().contains_key(*topic))
    };
    wait_until("the old messages cleared", cleared).await;

    let mut sent: Vec<String> = broker
        .sent()
        .into_iter()
        .filter(|it| it.payload.is_empty())
        .map(|it| it.topic)
        .collect();
    sent.sort_unstable();
    let mut expected = old.to_vec();
    expected.sort_unstable();
    assert_eq!(sent, expected);
    for topic in others {
        assert_eq!(broker.retained()[topic], "theirs");
    }
}

/// A printer's request sensor names the request only while its print job runs, links to it only
/// with a public URL, and goes when the printer is removed.
#[tokio::test]
async fn a_printer_s_request_sensor_follows_its_print_job_and_its_printer() {
    let broker = FakeHaBroker::start();
    let server = start(&broker, &[]);
    seed(&server).await;
    wait_until("the first look", || is_ready(&broker.retained())).await;
    let request = "rollcall/printer/1/request";
    let printing = broker.retained()[request].clone();
    assert!(printing.contains(r#""url":null"#), "{printing}");
    assert!(printing.contains(r#""requester":"frank""#), "{printing}");

    server
        .sql("UPDATE print_job SET result = 'finished' WHERE id = 2")
        .await;
    let ended = broker
        .wait_for_retained(request, |it| it.contains(r#""state":"None""#))
        .await;
    assert!(ended.contains(r#""requester":null"#), "{ended}");

    let session = server.session("admin").await;
    let removed = server.write(Method::DELETE, "/api/v1/printers/2", &session);
    assert_eq!(send(removed).await.status, 204);
    let config = "homeassistant/sensor/rollcall/printer_2_request/config";
    let gone = || {
        let retained = broker.retained();
        !retained.contains_key(config) && !retained.contains_key("rollcall/printer/2/request")
    };
    wait_until("the removed printer's sensor gone", gone).await;
    assert!(broker.retained().contains_key(request));
}

#[tokio::test]
async fn the_entities_are_unavailable_when_the_server_stops() {
    let broker = FakeHaBroker::start();
    let mut server = start(&broker, &[]);
    broker.wait_for_retained(TOTALS, |_| true).await;

    server.program.signal(Signal::SIGTERM);
    server.program.wait_for_exit();

    assert_eq!(broker.retained()[STATUS], "offline");
    let client = &broker.clients()[0];
    assert!(client.left_cleanly);
    let last = broker.sent().pop().unwrap();
    assert_eq!(
        (last.topic.as_str(), last.payload.as_str()),
        (STATUS, "offline")
    );
}

#[tokio::test]
async fn it_connects_again_when_the_broker_hangs_up() {
    let broker = FakeHaBroker::start();
    let server = start(&broker, &[]);
    broker.wait_for_retained(TOTALS, |_| true).await;

    broker.hang_up();
    broker.wait_for_clients(2).await;
    broker.wait_for_retained(STATUS, |it| it == "online").await;
    broker.wait_until_connected(1).await;

    let health = send(server.get("/api/v1/health")).await.json();
    assert_eq!(health["home_assistant"]["mqtt"], "connected");
    let totals = broker
        .sent()
        .into_iter()
        .filter(|it| it.topic == TOTALS)
        .count();
    assert!(totals >= 1);
}

#[tokio::test]
async fn a_broker_that_refuses_is_tried_again_and_the_link_shows_it() {
    let broker = FakeHaBroker::start();
    broker.answer_logins(&[ConnectReturnCode::NotAuthorized]);
    let server = start(&broker, &[]);

    broker.wait_for_clients(2).await;
    broker.wait_for_retained(TOTALS, |_| true).await;

    let health = send(server.get("/api/v1/health")).await.json();
    assert_eq!(health["home_assistant"]["mqtt"], "connected");
    let log = server.program.log();
    assert!(
        log.contains("Home Assistant MQTT: connection failed"),
        "{log}"
    );
    assert!(!log.contains(BROKER_PASSWORD), "{log}");
}

// --- Events ------------------------------------------------------------------------------------

/// The data of each event, with what differs on every run named in its place.
fn data(event: &support::fake_home_assistant::Request) -> Value {
    let mut data = event.json();
    // The spool's state when the event is fired, which depends on when the server looks.
    for field in ["event_id", "occurred_at", "state"] {
        if let Some(value) = data.get_mut(field) {
            *value = json!(field);
        }
    }
    json!({"type": event.event(), "data": data})
}

fn with_api(api: &FakeHaApi) -> Vec<(&'static str, String)> {
    let mut settings = api.settings();
    settings.push(("TZ", "America/Chicago".to_owned()));
    settings
}

#[tokio::test]
async fn each_spool_event_is_fired_once_whatever_made_it() {
    let api = FakeHaApi::start();
    let settings = with_api(&api);
    let shelf = Shelf::on(Server::start_with(&borrowed(&settings))).await;

    shelf.scan(&same_tag(1, "FF8000FF"), "received").await;
    let path = format!("{SPOOLS}/1/events");
    done(shelf.post(&path, json!({"action": "opened"})).await);
    done(shelf.post(&path, json!({"action": "empty"})).await);

    let events = api.wait_for_events::<3>().await;
    let shown: Vec<Value> = events.iter().map(data).collect();
    assert_json_snapshot!(shown);
    assert_eq!(events[2].json()["state"], "empty");
    for event in &events {
        assert_eq!(
            event.authorization.as_deref(),
            Some(&*format!("Bearer {TOKEN}"))
        );
        assert_eq!(event.content_type.as_deref(), Some("application/json"));
    }
    let id = shelf
        .server
        .value("SELECT id FROM event WHERE type = 'received'")
        .await
        .unwrap();
    let id = format!(
        "{}-{}-{}-{}-{}",
        &id[..8],
        &id[8..12],
        &id[12..16],
        &id[16..20],
        &id[20..]
    );
    assert_eq!(events[0].json()["event_id"], id);
    let occurred = events[0].json()["occurred_at"].as_str().unwrap().to_owned();
    assert!(occurred.ends_with("+00:00"), "{occurred}");
    assert!(!shelf.server.program.log().contains(TOKEN));
}

/// A restart never replays what happened before into automations, and an event undone before it
/// was fired never is.
#[tokio::test]
async fn only_events_recorded_while_it_runs_are_fired() {
    let api = FakeHaApi::start();
    let settings = with_api(&api);
    let shelf = Shelf::on(Server::start_with(&borrowed(&settings))).await;
    shelf
        .server
        .sql(
            "INSERT INTO product (id, filament_type, color_rgba, display_name, provisional,
                                  low_stock_threshold, created_at)
             VALUES (1, 'PLA', '000000FF', 'Black PLA', 0, 0, '2026-10-01 08:00:00.000000');
             INSERT INTO spool (id, product_id, state, created_at)
             VALUES (1, 1, 'sealed', '2026-10-01 08:00:00.000000');
             INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged)
             VALUES ('00000000000000000000000000000001', 1, 'received', 'ui',
                     '2026-10-01 08:00:00.000000', '2026-10-01 08:00:00.000000', 0);
             INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged)
             VALUES ('00000000000000000000000000000003', 1, 'revert', 'ui',
                     strftime('%Y-%m-%d %H:%M:%f000', 'now'), strftime('%Y-%m-%d %H:%M:%f000', 'now'),
                     0);
             INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged,
                                reverted_by)
             VALUES ('00000000000000000000000000000002', 1, 'opened', 'ui',
                     strftime('%Y-%m-%d %H:%M:%f000', 'now'), strftime('%Y-%m-%d %H:%M:%f000', 'now'),
                     0, '00000000000000000000000000000003');",
        )
        .await;

    let path = format!("{SPOOLS}/1/events");
    done(shelf.post(&path, json!({"action": "opened"})).await);

    let [event] = api.wait_for_events::<1>().await;
    assert_eq!(event.event(), Some("rollcall_spool_opened"));
    // Long enough for another look at the database.
    tokio::time::sleep(std::time::Duration::from_secs(6)).await;
    assert_eq!(api.events().len(), 1);
}

#[tokio::test]
async fn low_stock_is_fired_when_a_product_goes_low() {
    let api = FakeHaApi::start();
    let settings = with_api(&api);
    let server = Server::start_with(&borrowed(&settings));
    server
        .sql(
            "INSERT INTO product (id, filament_type, color_rgba, display_name, provisional,
                                  low_stock_threshold, created_at)
             VALUES (1, 'PETG', 'ff8000ff', 'Orange PETG \"Ü\"', 0, 0, '2026-10-01 08:00:00.000000');
             INSERT INTO spool (product_id, state, created_at)
             VALUES (1, 'sealed', '2026-10-01 08:00:00.000000'),
                    (1, 'sealed', '2026-10-01 08:00:00.000000');
             INSERT INTO shopping_list_item (product_id, on_order) VALUES (1, 1);",
        )
        .await;
    // Long enough for a look at the database that sees it as it is.
    tokio::time::sleep(std::time::Duration::from_secs(6)).await;

    server
        .sql("UPDATE product SET low_stock_threshold = 2")
        .await;

    let [event] = api.wait_for_events::<1>().await;
    assert_json_snapshot!(data(&event));
}

#[tokio::test]
async fn a_token_home_assistant_refuses_shows_as_failing() {
    let api = FakeHaApi::start();
    let settings = [("HA_URL", api.url.as_str()), ("HA_TOKEN", "a-wrong-token")];
    let shelf = Shelf::on(Server::start_with(&settings)).await;
    let health = async || send(shelf.server.get("/api/v1/health")).await.json();
    assert_eq!(health().await["home_assistant"]["events"], "ready");

    shelf.scan(&same_tag(1, "FF8000FF"), "received").await;
    api.wait_for_requests(1).await;
    wait_until_events_are(&shelf.server, "failing").await;

    // Never tried again.
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    assert_eq!(api.requests().len(), 1);
    let log = shelf.server.program.log();
    assert!(
        log.contains("rollcall_spool_received not sent: refused (401)"),
        "{log}"
    );
    assert!(!log.contains("a-wrong-token"), "{log}");
}

#[tokio::test]
async fn an_event_that_fails_is_tried_again() {
    let api = FakeHaApi::start();
    api.answer_events(&[500]);
    let settings = with_api(&api);
    let shelf = Shelf::on(Server::start_with(&borrowed(&settings))).await;

    shelf.scan(&same_tag(1, "FF8000FF"), "received").await;
    let [event] = api.wait_for_events::<1>().await;

    assert_eq!(event.event(), Some("rollcall_spool_received"));
    assert_eq!(api.requests().len(), 2);
    wait_until_events_are(&shelf.server, "ready").await;
}

async fn wait_until_events_are(server: &Server, state: &str) {
    for _ in 0..100 {
        let health = send(server.get("/api/v1/health")).await.json();
        if health["home_assistant"]["events"] == state {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the events never were {state}");
}

/// Saving the settings starts the links again with them, at once.
#[tokio::test]
async fn saved_settings_apply_at_once() {
    let broker = FakeHaBroker::start();
    let server = Server::start();
    let session = server.session("admin").await;
    let values = json!({"values": {
        "mqtt_url": broker.url(), "mqtt_user": BROKER_USER, "mqtt_password": BROKER_PASSWORD,
    }});

    let saved = server.write(Method::PUT, "/api/v1/settings/home-assistant", &session);
    assert_eq!(send(saved.json(&values)).await.status, 200);

    broker.wait_for_retained(TOTALS, |_| true).await;
    let reset = "/api/v1/settings/home-assistant/mqtt_url";
    assert_eq!(
        send(server.write(Method::DELETE, reset, &session))
            .await
            .status,
        204
    );
    broker.wait_for_retained(STATUS, |it| it == "offline").await;
    assert!(broker.clients()[0].left_cleanly);
}
