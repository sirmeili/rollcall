//! The printers on the Devices page, for Admins: adding, editing, testing and removing one, and
//! seeing how its link is, its certificate pin and its AMS slots. The access code is never shown:
//! not in an answer, nor in an error.

mod support;

use insta::assert_json_snapshot;
use reqwest::Method;
use rumqttc::mqttbytes::v4::ConnectReturnCode;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::fake_broker::{ACCESS_CODE, FakeBroker};
use support::printers::{PRINTERS, eventually};
use support::saved::{SavedDatabase, seal, settings_key};
use support::server::Server;

const CODE: &str = "code1234";

fn new_printer() -> Value {
    json!({"name": "P1S", "host": "192.0.2.40", "serial": "01P00A1", "access_code": CODE})
}

fn with(mut body: Value, changes: Value) -> Value {
    body.as_object_mut()
        .unwrap()
        .extend(changes.as_object().unwrap().clone());
    body
}

struct Devices {
    server: Server,
    admin: String,
}

impl Devices {
    async fn new() -> Self {
        Self::on(Server::start()).await
    }

    async fn on(server: Server) -> Self {
        let admin = server.machine_token("admin").await;
        Self { server, admin }
    }

    async fn ask(&self, method: Method, path: &str, body: &Value) -> Answer {
        let request = self.server.request(method, &format!("{PRINTERS}{path}"));
        send(request.bearer_auth(&self.admin).json(body)).await
    }

    async fn add(&self, changes: Value) -> Value {
        let answer = self
            .ask(Method::POST, "", &with(new_printer(), changes))
            .await;
        assert_eq!(answer.status, 201, "{}", answer.text);
        answer.json()
    }

    async fn list(&self) -> Answer {
        send(self.server.get(PRINTERS).bearer_auth(&self.admin)).await
    }

    async fn listed(&self) -> Vec<Value> {
        let answer = self.list().await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        answer.json().as_array().unwrap().clone()
    }
}

/// A printer with a slot of each kind, last heard from long ago, with no access code.
const WITH_SLOTS: &str = "
    INSERT INTO printer (id, name, serial, host, port, cert_sha256, last_report_at) VALUES
        (1, 'P1S', '01P00A1', '192.0.2.40', 8883,
         'abababababababababababababababababababababababababababababababab',
         '2026-11-01 09:00:00.000000');
    INSERT INTO product (id, material_id, filament_type, color_rgba, display_name,
                         low_stock_threshold, provisional, from_ams, created_at) VALUES
        (1, 'GFA00', 'PLA', '000000FF', 'PLA Basic #000000', 0, 1, 1,
         '2026-11-01 09:00:00.000000');
    INSERT INTO spool (id, tray_uid, product_id, state, opened_at, net_weight_g, grams_left_g,
                       remaining_pct, created_at) VALUES
        (1, 'A1B2C3D4E5F60718293A4B5C6D7E8F90', 1, 'open', '2026-11-01 09:00:00.000000', 1000,
         850, 85, '2026-11-01 09:00:00.000000');
    INSERT INTO printer_slot (printer_id, ams_index, tray_index, tray_uuid, spool_id,
                              filament_type, color_rgba, remaining_pct, updated_at) VALUES
        (1, 0, 0, 'A1B2C3D4E5F60718293A4B5C6D7E8F90', 1, 'PLA', '000000FF', 85,
         '2026-11-01 09:00:00.000000'),
        (1, 0, 1, NULL, NULL, NULL, NULL, NULL, '2026-11-01 09:00:00.000000'),
        (1, 0, 2, NULL, NULL, 'PETG', 'FF6A13FF', NULL, '2026-11-01 09:00:00.000000');
";

#[tokio::test]
async fn printers_show_their_link_pin_and_slots() {
    let devices = Devices::new().await;
    devices.server.sql(WITH_SLOTS).await;

    let answer = devices.list().await;

    assert_eq!(answer.status, 200, "{}", answer.text);
    assert_json_snapshot!(answer.json());
}

#[tokio::test]
async fn a_printer_is_online_when_it_reported_in_the_last_five_minutes() {
    let devices = Devices::new().await;
    devices
        .server
        .sql(
            "INSERT INTO printer (id, name, serial, host, last_report_at) VALUES
                 (1, 'A', 'S1', 'h', strftime('%Y-%m-%d %H:%M:%f000', 'now', '-294 seconds')),
                 (2, 'B', 'S2', 'h', strftime('%Y-%m-%d %H:%M:%f000', 'now', '-306 seconds')),
                 (3, 'C', 'S3', 'h', NULL)",
        )
        .await;

    let listed = devices.listed().await;

    let seen: Vec<(Value, Value, Value, Value)> = listed
        .iter()
        .map(|printer| {
            (
                printer["name"].clone(),
                printer["online"].clone(),
                printer["configured"].clone(),
                printer["connection"].clone(),
            )
        })
        .collect();
    let not_configured = || (json!(false), json!("not_configured"));
    let row = |name: &str, online: bool| {
        let (configured, connection) = not_configured();
        (json!(name), json!(online), configured, connection)
    };
    assert_eq!(seen, [row("A", true), row("B", false), row("C", false)]);
}

#[tokio::test]
async fn unpinning_forgets_the_certificate() {
    let devices = Devices::new().await;
    devices.server.sql(WITH_SLOTS).await;

    let answer = devices.ask(Method::POST, "/1/unpin", &json!({})).await;

    assert_eq!(answer.status, 200, "{}", answer.text);
    assert_eq!(answer.json()["pinned_sha256"], Value::Null);
    let stored = devices
        .server
        .value("SELECT cert_sha256 FROM printer")
        .await;
    assert_eq!(stored, None);
    let missing = devices.ask(Method::POST, "/999/unpin", &json!({})).await;
    assert_json_snapshot!((missing.status, missing.json()));
}

#[tokio::test]
async fn adding_one_seals_its_access_code_and_connects_to_it() {
    let broker = FakeBroker::start();
    let devices = Devices::new().await;

    let changes = json!({"name": "  Garage P1S ", "host": "127.0.0.1", "port": broker.port,
                         "access_code": ACCESS_CODE});
    let body = devices.add(changes).await;

    let shown: Vec<&Value> = [
        "name",
        "port",
        "serial",
        "access_code_set",
        "access_code_unreadable",
        "pinned_sha256",
        "slots",
    ]
    .iter()
    .map(|field| &body[field])
    .collect();
    assert_eq!(
        json!(shown),
        json!(["Garage P1S", broker.port, "01P00A1", true, false, null, []])
    );
    let sealed = devices
        .server
        .value("SELECT access_code FROM printer")
        .await
        .unwrap();
    assert!(!sealed.contains(ACCESS_CODE));
    assert!(!devices.list().await.text.contains(ACCESS_CODE));
    // It connects with the access code, which proves that it can open it.
    eventually("the server to log in", || async {
        let clients = broker.clients();
        clients
            .iter()
            .any(|client| client.access_code == ACCESS_CODE)
            .then_some(())
    })
    .await;
}

#[tokio::test]
async fn a_serial_is_used_once() {
    let devices = Devices::new().await;
    let first = devices.add(json!({})).await;

    let again = devices.ask(Method::POST, "", &new_printer()).await;
    let second = devices.add(json!({"serial": "OTHER"})).await;
    let path = format!("/{}", second["id"]);
    let taken = devices
        .ask(Method::PATCH, &path, &json!({"serial": "01P00A1"}))
        .await;
    // A printer may keep its own.
    let path = format!("/{}", first["id"]);
    let same = devices
        .ask(Method::PATCH, &path, &json!({"serial": "01P00A1"}))
        .await;

    assert_json_snapshot!([(again.status, again.json()), (taken.status, taken.json())]);
    assert_eq!(same.status, 200, "{}", same.text);
}

#[tokio::test]
async fn bad_values_are_refused_without_repeating_them() {
    let devices = Devices::new().await;
    let mut refusals = Vec::new();

    for changes in [
        json!({"name": ""}),
        json!({"name": " "}),
        json!({"name": "x".repeat(101)}),
        json!({"host": "http://printer"}),
        json!({"host": "user@printer"}),
        json!({"port": 0}),
        json!({"port": 70000}),
        json!({"port": "8883"}),
        json!({"serial": "has space"}),
        json!({"access_code": ""}),
        json!({"access_code": "y".repeat(65)}),
        json!({"access_code": 5}),
        json!({"extra": 1}),
        json!({"name": null}),
    ] {
        let answer = devices
            .ask(Method::POST, "", &with(new_printer(), changes.clone()))
            .await;
        assert!(!answer.text.contains(CODE), "{}", answer.text);
        assert!(!answer.text.contains(&"y".repeat(65)), "{}", answer.text);
        refusals.push((changes, answer.status, answer.json()));
    }
    let missing = devices.ask(Method::POST, "", &json!({})).await;
    refusals.push((json!({}), missing.status, missing.json()));

    assert_json_snapshot!(refusals);
}

#[tokio::test]
async fn editing_keeps_the_pin_and_the_access_code_unless_given() {
    let broker = FakeBroker::start();
    let devices = Devices::new().await;
    let body = devices
        .add(json!({"host": "127.0.0.1", "port": broker.port, "access_code": ACCESS_CODE}))
        .await;
    let path = format!("/{}", body["id"]);
    eventually("the pin", || async {
        let pin = devices
            .server
            .value("SELECT cert_sha256 FROM printer")
            .await;
        pin.filter(|pin| *pin == broker.sha256)
    })
    .await;
    let sealed = devices
        .server
        .value("SELECT access_code FROM printer")
        .await;

    let edited = devices
        .ask(
            Method::PATCH,
            &path,
            &json!({"name": "Garage", "port": broker.port}),
        )
        .await;

    assert_eq!(edited.status, 200, "{}", edited.text);
    let edited = edited.json();
    assert_eq!(
        (&edited["name"], &edited["host"], &edited["pinned_sha256"]),
        (&json!("Garage"), &json!("127.0.0.1"), &json!(broker.sha256))
    );
    let now = devices
        .server
        .value("SELECT access_code FROM printer")
        .await;
    assert_eq!(now, sealed);

    // A new access code is used at once.
    let changed = devices
        .ask(Method::PATCH, &path, &json!({"access_code": "newcode9"}))
        .await;
    assert_eq!(changed.status, 200, "{}", changed.text);
    eventually("a login with the new code", || async {
        let clients = broker.clients();
        clients
            .iter()
            .any(|client| client.access_code == "newcode9")
            .then_some(())
    })
    .await;
    let missing = devices.ask(Method::PATCH, "/999", &json!({})).await;
    assert_eq!(
        (missing.status, missing.json()),
        (404, json!({"detail": "no such printer"}))
    );
}

#[tokio::test]
async fn removing_one_forgets_it_and_its_slots_and_stops_watching_it() {
    let broker = FakeBroker::start();
    let devices = Devices::new().await;
    let body = devices
        .add(json!({"host": "127.0.0.1", "port": broker.port, "access_code": ACCESS_CODE}))
        .await;
    broker.wait_for_subscriber("device/01P00A1/report").await;
    let id = &body["id"];
    devices
        .server
        .sql(&format!(
            "INSERT INTO printer_slot (printer_id, ams_index, tray_index, updated_at)
             VALUES ({id}, 0, 0, '2026-11-01 09:00:00.000000')"
        ))
        .await;

    let removed = devices
        .ask(Method::DELETE, &format!("/{id}"), &json!({}))
        .await;

    assert_eq!((removed.status, removed.text.as_str()), (204, ""));
    let left = "SELECT (SELECT count(*) FROM printer) + (SELECT count(*) FROM printer_slot)";
    assert_eq!(devices.server.count(left).await, 0);
    eventually("the server to hang up", || async {
        let before = broker.messages().len();
        broker.publish("device/01P00A1/report", "{}");
        // A message that nobody subscribed to is only recorded.
        (broker.messages().len() == before + 1).then_some(())
    })
    .await;
    let again = devices
        .ask(Method::DELETE, &format!("/{id}"), &json!({}))
        .await;
    assert_eq!(again.status, 404);
}

/// A printer saved without an access code: the server doesn't connect to it.
const WITHOUT_CODE: &str = "INSERT INTO printer (id, name, serial, host, port)
                            VALUES (1, 'Old', 'OLD', '192.0.2.40', 8883)";

#[tokio::test]
async fn the_test_connects_once_with_the_values_entered_and_saves_nothing() {
    let broker = FakeBroker::start();
    let devices = Devices::new().await;
    devices.server.sql(WITHOUT_CODE).await;
    let entered = json!({"host": "127.0.0.1", "port": broker.port, "access_code": ACCESS_CODE});

    let ok = devices.ask(Method::POST, "/1/test", &entered).await;
    let wrong_code = with(entered.clone(), json!({"access_code": "wrong99"}));
    let refused = devices.ask(Method::POST, "/1/test", &wrong_code).await;
    let nowhere = with(entered.clone(), json!({"port": 1}));
    let unreachable = devices.ask(Method::POST, "/1/test", &nowhere).await;

    assert_json_snapshot!([
        (ok.status, ok.json()),
        (refused.status, refused.json()),
        (unreachable.status, unreachable.json()),
    ]);
    let clients: Vec<String> = broker
        .clients()
        .into_iter()
        .map(|c| c.access_code)
        .collect();
    assert_eq!(clients, [ACCESS_CODE, "wrong99"]);
    let stored = "SELECT host || ' ' || port || ' ' || coalesce(cert_sha256, 'no pin')
                  || ' ' || coalesce(access_code, 'no code') FROM printer";
    let stored = devices.server.value(stored).await;
    assert_eq!(stored.as_deref(), Some("192.0.2.40 8883 no pin no code"));
}

/// Only a refused user name or password is a refused access code. (A refused protocol version
/// isn't here: Python tried MQTT 3.1 then, which the fake printer doesn't read.)
#[tokio::test]
async fn the_test_tells_a_refused_access_code_from_another_refusal() {
    let broker = FakeBroker::start();
    let devices = Devices::new().await;
    devices.server.sql(WITHOUT_CODE).await;
    let entered = json!({"host": "127.0.0.1", "port": broker.port, "access_code": ACCESS_CODE});
    let mut answers = Vec::new();

    for code in [
        ConnectReturnCode::BadClientId,
        ConnectReturnCode::ServiceUnavailable,
        ConnectReturnCode::BadUserNamePassword,
        ConnectReturnCode::NotAuthorized,
    ] {
        broker.refuse_with(code);
        let answer = devices.ask(Method::POST, "/1/test", &entered).await;
        answers.push((answer.status, answer.json()["result"].clone()));
    }

    let error = (200, json!("error"));
    let refused = (200, json!("refused"));
    assert_eq!(answers, [error.clone(), error, refused.clone(), refused]);
}

#[tokio::test]
async fn the_test_never_sends_the_access_code_to_another_certificate() {
    let broker = FakeBroker::start();
    let devices = Devices::new().await;
    devices.server.sql(WITHOUT_CODE).await;
    let pin = "ab".repeat(32);
    devices
        .server
        .sql(&format!("UPDATE printer SET cert_sha256 = '{pin}'"))
        .await;
    let entered = json!({"host": "127.0.0.1", "port": broker.port, "access_code": ACCESS_CODE});

    let answer = devices.ask(Method::POST, "/1/test", &entered).await;

    assert_eq!(
        (answer.status, answer.json()),
        (200, json!({"result": "pin_mismatch"}))
    );
    assert!(broker.clients().is_empty());
}

#[tokio::test]
async fn the_test_uses_the_saved_access_code_or_needs_one() {
    let broker = FakeBroker::start();
    let database = SavedDatabase::new();
    database.save_printer(1, "Saved", 1, ACCESS_CODE).await;
    database
        .sql(WITHOUT_CODE.replace("(1, 'Old'", "(2, 'Old'").as_str())
        .await;
    let server = Server::start_in(database.folder, &[("SETTINGS_KEY", &settings_key())]);
    let devices = Devices::on(server).await;
    let here = json!({"host": "127.0.0.1", "port": broker.port});

    let saved = devices.ask(Method::POST, "/1/test", &here).await;
    let without = devices.ask(Method::POST, "/2/test", &here).await;
    let missing = devices.ask(Method::POST, "/999/test", &here).await;

    assert_json_snapshot!([
        (saved.status, saved.json()),
        (without.status, without.json()),
        (missing.status, missing.json()),
    ]);
    let listed = devices.listed().await;
    assert_eq!(listed[0]["access_code_set"], false, "{listed:?}");
}

#[tokio::test]
async fn an_access_code_that_cannot_be_opened_is_reported() {
    let database = SavedDatabase::new();
    database.save_printer(1, "Saved", 1, ACCESS_CODE).await;
    // Sealed for another printer: it can't be moved to this one.
    let other = seal("printer:9:access_code", ACCESS_CODE);
    database
        .sql(&format!(
            "INSERT INTO printer (id, name, serial, host, port, access_code)
             VALUES (2, 'Moved', 'MOVED', '127.0.0.1', 1, '{other}'),
                    (3, 'Junk', 'JUNK', '127.0.0.1', 1, 'v1:not-sealed-with-this-key')"
        ))
        .await;
    let server = Server::start_in(database.folder, &[("SETTINGS_KEY", &settings_key())]);
    let devices = Devices::on(server).await;

    let listed = devices.listed().await;

    let seen: Vec<Value> = listed
        .iter()
        .map(|printer| {
            json!([
                printer["name"],
                printer["access_code_set"],
                printer["access_code_unreadable"],
                printer["configured"]
            ])
        })
        .collect();
    assert_eq!(
        seen,
        [
            json!(["Junk", true, true, false]),
            json!(["Moved", true, true, false]),
            json!(["Saved", true, false, true]),
        ]
    );
}

#[tokio::test]
async fn saved_values_that_no_printer_can_have_are_not_connected_to() {
    let database = SavedDatabase::new();
    database.save_printer(1, "Saved", 1, ACCESS_CODE).await;
    database
        .sql("UPDATE printer SET serial = 'has space'")
        .await;
    let server = Server::start_in(database.folder, &[("SETTINGS_KEY", &settings_key())]);
    let devices = Devices::on(server).await;

    let listed = devices.listed().await;

    assert_eq!(
        (&listed[0]["configured"], &listed[0]["connection"]),
        (&json!(false), &json!("not_configured"))
    );
}

#[tokio::test]
async fn only_admins_see_or_change_the_printers() {
    let server = Server::start();
    server.sql(WITHOUT_CODE).await;
    let mut seen = Vec::new();
    for role in ["editor", "viewer"] {
        let token = server.machine_token(role).await;
        for (method, path) in [
            (Method::GET, PRINTERS.to_owned()),
            (Method::POST, PRINTERS.to_owned()),
            (Method::PATCH, format!("{PRINTERS}/1")),
            (Method::DELETE, format!("{PRINTERS}/1")),
            (Method::POST, format!("{PRINTERS}/1/test")),
            (Method::POST, format!("{PRINTERS}/1/unpin")),
        ] {
            let request = server.request(method.clone(), &path).bearer_auth(&token);
            let answer = send(request.json(&new_printer())).await;
            seen.push(format!(
                "{role} {method} {path}: {} {}",
                answer.status, answer.text
            ));
        }
    }
    let nobody = send(server.get(PRINTERS)).await;
    seen.push(format!("nobody: {} {}", nobody.status, nobody.text));

    assert_json_snapshot!(seen);
}

#[tokio::test]
async fn the_printers_in_printers_are_added_once() {
    let broker = FakeBroker::start();
    let printers = broker.printers("Fake", "FAKE01");
    let server = Server::start_with(&[("PRINTERS", &printers)]);
    let devices = Devices::on(server).await;
    let listed = devices.listed().await;
    assert_eq!(
        (
            &listed[0]["name"],
            &listed[0]["serial"],
            &listed[0]["access_code_set"]
        ),
        (&json!("Fake"), &json!("FAKE01"), &json!(true))
    );
    assert_eq!(listed[0]["configured"], true);
    assert!(!listed[0].to_string().contains("fake-access-code"));
    let id = &listed[0]["id"];
    let removed = devices
        .ask(Method::DELETE, &format!("/{id}"), &json!({}))
        .await;
    assert_eq!(removed.status, 204);

    // The database, and the admin's token in it, are kept.
    let admin = devices.admin;
    let server = devices.server.start_again(&[("PRINTERS", &printers)]);
    let again = Devices { server, admin };

    assert_eq!(again.listed().await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_printer_from_before_takes_the_values_in_printers() {
    let broker = FakeBroker::start();
    let database = SavedDatabase::new();
    database
        .sql(
            "INSERT INTO printer (id, name, serial, host, port)
             VALUES (7, 'Old name', 'FAKE01', '192.0.2.1', 8883)",
        )
        .await;
    let printers = broker.printers("Fake", "FAKE01");
    let server = Server::start_in(database.folder, &[("PRINTERS", &printers)]);
    let devices = Devices::on(server).await;

    let listed = devices.listed().await;

    let printer = &listed[0];
    assert_eq!(
        json!([
            printer["id"],
            printer["name"],
            printer["host"],
            printer["port"],
            printer["access_code_set"]
        ]),
        json!([7, "Fake", "127.0.0.1", broker.port, true])
    );
    eventually("the server to log in", || async {
        (!broker.clients().is_empty()).then_some(())
    })
    .await;
}
