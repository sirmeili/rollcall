//! A printer that the server watches. The fake broker stands in for it, and a test speaks for it
//! with reports, some of them captured from a P1S.
//!
//! ```ignore
//! let server = Server::start();
//! let broker = FakeBroker::start();
//! let admin = server.machine_token("admin").await;
//! let printer = Watched::add(&server, &admin, &broker, "P1S", "FAKE01").await;
//! printer.play(&capture("p1s-print-paused"));
//! ```

use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use openssl::hash::MessageDigest;
use reqwest::Method;
use serde_json::{Value, json};

use super::answer::send;
use super::callers::hash;
use super::fake_broker::{ACCESS_CODE, FakeBroker};
use super::server::Server;

pub const PRINTERS: &str = "/api/v1/printers";
pub const STATUS: &str = "/api/v1/printers/status";
pub const CURRENT_JOBS: &str = "/api/v1/printers/current-jobs";

/// The task IDs of the jobs in the two captures, and the names that redacting gave them.
pub const PAUSED_TASK: &str = "1503548827";
pub const STOPPED_TASK: &str = "1503592344";
pub const PAUSED_NAME: &str = "redacted-bbae3bb6ea8c";
pub const STOPPED_NAME: &str = "redacted-33ea2e24f46c";

/// The folder of the captured reports.
pub fn reports() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../server/tests/printer/reports")
}

/// One report in that folder, as it is.
pub fn report(name: &str) -> String {
    fs::read_to_string(reports().join(name)).unwrap()
}

/// A tray UID made from a redacted one, the same each time.
pub fn hex_uid(redacted: &str) -> String {
    let digest = openssl::hash::hash(MessageDigest::md5(), redacted.as_bytes()).unwrap();
    digest.iter().map(|byte| format!("{byte:02X}")).collect()
}

/// A captured print's reports, one per line, with tray UIDs that look real, so that the AMS tracks
/// the spools as it does a real printer's.
pub fn capture(name: &str) -> Vec<String> {
    let text = report(&format!("{name}.jsonl"));
    let lines = text.lines().filter(|line| !line.trim().is_empty());
    lines.map(real_uids).collect()
}

fn real_uids(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    let marker = "\"tray_uuid\": \"redacted-";
    while let Some(start) = rest.find(marker) {
        let (before, after) = rest.split_at(start + "\"tray_uuid\": \"".len());
        out.push_str(before);
        let end = after.find('"').unwrap();
        out.push_str(&hex_uid(&after[..end]));
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// The printer's `gcode_state` in a report, if it says.
pub fn state_of(line: &str) -> Option<String> {
    let report: Value = serde_json::from_str(line).unwrap();
    report["print"]["gcode_state"].as_str().map(str::to_owned)
}

/// Where the first report with this state is, after `from`.
pub fn first(lines: &[String], from: usize, state: &str) -> usize {
    let found = lines.iter().enumerate().skip(from);
    let mut found = found.filter(|(_, line)| state_of(line).as_deref() == Some(state));
    found.next().expect(state).0
}

/// Where the first report of this field with this value is.
pub fn first_with(lines: &[String], field: &str, value: i64) -> usize {
    let is_it = |line: &String| {
        let report: Value = serde_json::from_str(line).unwrap();
        report["print"][field] == value
    };
    lines.iter().position(is_it).expect(field)
}

/// The same reports for another task.
pub fn with_task(lines: &[String], old: &str, new: &str) -> Vec<String> {
    lines.iter().map(|line| line.replace(old, new)).collect()
}

/// The same reports without their AMS, so they change no stock.
pub fn without_ams(lines: &[String]) -> Vec<String> {
    let strip = |line: &String| {
        let mut report: Value = serde_json::from_str(line).unwrap();
        let print = report["print"].as_object_mut().unwrap();
        print.remove("ams");
        print.remove("vt_tray");
        report.to_string()
    };
    lines.iter().map(strip).collect()
}

/// The paused capture as a job of its own task: the reports until it runs, and the rest.
pub fn finished_print(task: &str) -> (Vec<String>, Vec<String>) {
    let paused = with_task(&capture("p1s-print-paused"), PAUSED_TASK, task);
    let start = first(&paused, 0, "PREPARE");
    let (before, after) = paused.split_at(start + 1);
    (before.to_vec(), after.to_vec())
}

/// The stopped capture as a job of its own task: the reports until it runs, and the rest.
pub fn failed_print(task: &str) -> (Vec<String>, Vec<String>) {
    let stopped = with_task(&capture("p1s-print-stopped"), STOPPED_TASK, task);
    let start = first(&stopped, 0, "PREPARE");
    let (before, after) = stopped.split_at(start + 1);
    (before.to_vec(), after.to_vec())
}

/// A report with one AMS unit of four slots: each a tray UID (or none), its remaining percent
/// and the rest of the tray.
pub fn ams(trays: &[Value]) -> String {
    let trays: Vec<Value> = trays
        .iter()
        .enumerate()
        .map(|(id, tray)| {
            let mut tray = tray.clone();
            tray["id"] = json!(id.to_string());
            tray
        })
        .collect();
    json!({"print": {"ams": {"ams": [{"id": "0", "tray": trays}]}}}).to_string()
}

/// A printer that the server connects to, at the fake broker.
pub struct Watched<'a> {
    pub server: &'a Server,
    pub broker: &'a FakeBroker,
    pub id: i64,
    pub serial: String,
    editor: String,
    marks: std::cell::Cell<i64>,
}

impl<'a> Watched<'a> {
    /// Add a printer on the Devices page, as `admin`, and wait until the server listens to it.
    pub async fn add(
        server: &'a Server,
        admin: &str,
        broker: &'a FakeBroker,
        name: &str,
        serial: &str,
    ) -> Self {
        let body = json!({
            "name": name, "host": "127.0.0.1", "port": broker.port, "serial": serial,
            "access_code": ACCESS_CODE,
        });
        let request = server.request(Method::POST, PRINTERS).bearer_auth(admin);
        let answer = send(request.json(&body)).await;
        assert_eq!(answer.status, 201, "{}", answer.text);
        Self::listened(
            server,
            broker,
            answer.json()["id"].as_i64().unwrap(),
            serial,
        )
        .await
    }

    /// Point a printer that is in the database at the fake broker, and wait until the server
    /// listens to it.
    pub async fn moved_here(
        server: &'a Server,
        admin: &str,
        broker: &'a FakeBroker,
        id: i64,
        serial: &str,
    ) -> Self {
        let body = json!({"host": "127.0.0.1", "port": broker.port, "access_code": ACCESS_CODE});
        let path = format!("{PRINTERS}/{id}");
        let request = server.request(Method::PATCH, &path).bearer_auth(admin);
        let answer = send(request.json(&body)).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        Self::listened(server, broker, id, serial).await
    }

    /// A printer that the server was started with.
    pub async fn listened(
        server: &'a Server,
        broker: &'a FakeBroker,
        id: i64,
        serial: &str,
    ) -> Self {
        broker
            .wait_for_subscriber(&format!("device/{serial}/report"))
            .await;
        let editor = format!("rcm_printer-{id}-editor");
        // Kept in the database when the server starts again.
        server
            .sql(&format!(
                "INSERT OR IGNORE INTO machine_token (name, role, token_hash, created_at)
                 VALUES ('{editor}', 'editor', '{}', '2026-11-01 08:00:00.000000')",
                hash(&editor)
            ))
            .await;
        Self {
            server,
            broker,
            id,
            serial: serial.to_owned(),
            editor,
            marks: std::cell::Cell::new(0),
        }
    }

    /// Send reports, as the printer does.
    pub fn play(&self, reports: &[String]) {
        let topic = format!("device/{}/report", self.serial);
        for report in reports {
            self.broker.publish(&topic, report);
        }
    }

    pub fn say(&self, report: &str) {
        self.play(&[report.to_owned()]);
    }

    /// The printer as printer status shows it.
    pub async fn status(&self) -> Value {
        let answer = send(self.server.get(STATUS).bearer_auth(&self.editor)).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        let mut printers = answer.json();
        let printers = printers.as_array_mut().unwrap();
        let this = printers.iter_mut().find(|printer| printer["id"] == self.id);
        this.unwrap().take()
    }

    /// The printer's current job, as printer status shows it.
    pub async fn live(&self) -> Value {
        self.status().await["current_job"].take()
    }

    /// Wait until the server has dealt with every report so far. The printer's job must have a
    /// state. The minutes left become a number that it never reports.
    pub async fn settled(&self) {
        let mark = 90_000 + self.marks.get();
        self.marks.set(self.marks.get() + 1);
        self.say(&json!({"print": {"mc_remaining_time": mark}}).to_string());
        eventually("the server to read the reports", || async {
            (self.live().await["remaining_minutes"] == mark).then_some(())
        })
        .await;
    }
}

/// Ask until there is an answer.
pub async fn eventually<T, F: Future<Output = Option<T>>>(
    what: &str,
    mut ask: impl FnMut() -> F,
) -> T {
    for _ in 0..200 {
        if let Some(found) = ask().await {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("waited too long for {what}")
}

/// Ask the database until a query gives this value.
pub async fn until_stored(server: &Server, query: &str, expected: &str) {
    eventually(&format!("{query} to give {expected}"), || async {
        let found = server.value(&format!("SELECT ({query})")).await;
        (found.as_deref() == Some(expected)).then_some(())
    })
    .await;
}
