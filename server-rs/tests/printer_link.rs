//! The server's connection to a printer: the certificate it pins, and that what the printer
//! reports arrives. `rc-fakeprinter` is the printer.

mod support;

use std::time::Duration;

use serde_json::Value;
use support::answer::send;
use support::fake_broker::{ACCESS_CODE, FakeBroker};
use support::saved::{SavedDatabase, settings_key};
use support::server::Server;
use support::tool::{Tool, report};

/// The server's only printer, as an Admin sees it, once `done` is content with it.
async fn printer_once(server: &Server, done: impl Fn(&Value) -> bool) -> Value {
    let admin = server.machine_token("admin").await;
    let mut printer = Value::Null;
    for _ in 0..100 {
        let answer = send(server.get("/api/v1/printers").bearer_auth(&admin)).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        printer = answer.json()[0].take();
        if done(&printer) {
            return printer;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("waited too long for the printer: {printer}")
}

#[tokio::test]
async fn a_new_printer_is_pinned_and_its_ams_is_read() {
    let broker = FakeBroker::start();
    let folder = tempfile::tempdir().unwrap();
    let (port, full) = (broker.port.to_string(), report("pushall.json"));
    let full = full.to_str().unwrap();
    let _printer = Tool::new("rc-fakeprinter", folder.path())
        .arguments(&["--port", &port, "--serial", "FAKE01", "--report", full])
        .set("RC_ACCESS_CODE", ACCESS_CODE)
        // It runs until the test ends.
        .killed_on_purpose()
        .start();
    broker.wait_for_subscriber("device/FAKE01/request").await;

    let server = Server::start_with(&[("PRINTERS", &broker.printers("Fake", "FAKE01"))]);

    let has_report = |printer: &Value| !printer["last_report_at"].is_null();
    let printer = printer_once(&server, has_report).await;
    assert_eq!(printer["pinned_sha256"], broker.sha256);
    assert_eq!(printer["connection"], "connected");
    assert!(!server.program.log().contains(ACCESS_CODE));
    // The two spools with a Bambu tag in the report's four slots.
    let spools = server.value("SELECT count(*) FROM spool").await;
    assert_eq!(spools.as_deref(), Some("2"));
}

#[tokio::test]
async fn a_printer_with_another_certificate_never_gets_the_access_code() {
    let broker = FakeBroker::start();
    let database = SavedDatabase::new();
    database
        .save_printer(1, "Fake", broker.port, ACCESS_CODE)
        .await;
    let pin = "0".repeat(64);
    database
        .sql(&format!("UPDATE printer SET cert_sha256 = '{pin}'"))
        .await;

    let server = Server::start_in(database.folder, &[("SETTINGS_KEY", &settings_key())]);

    let refused = |printer: &Value| printer["connection"] == "pin_mismatch";
    let printer = printer_once(&server, refused).await;
    assert_eq!(printer["presented_sha256"], broker.sha256);
    assert_eq!(printer["pinned_sha256"], pin);
    assert!(broker.connections() > 0);
    assert_eq!(broker.clients().len(), 0);
}
