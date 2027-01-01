//! The print jobs that a printer runs, from the reports it sends, over MQTT from the fake printer:
//! the captured prints of a P1S played back. And the printer's job live, as printer status and
//! the Printer page show it.
//!
//! - A job is recorded from the first report that shows it running with a task ID, and ends with
//!   the first that shows it finished or failed. One only ever seen ended isn't recorded.
//! - A job replaced by another without an end ended unseen. One that ended while nobody listened
//!   ends when the printer is heard again.
//! - Each AMS slot that a job prints from is kept with the spool in it then.

mod support;

use insta::assert_json_snapshot;
use serde_json::{Value, json};
use support::answer::send;
use support::fake_broker::FakeBroker;
use support::printers::{
    CURRENT_JOBS, PAUSED_NAME, PAUSED_TASK, STATUS, STOPPED_NAME, STOPPED_TASK, Watched, capture,
    eventually, first, first_with, hex_uid, until_stored,
};
use support::server::Server;

struct Printing {
    server: Server,
    broker: FakeBroker,
    admin: String,
}

impl Printing {
    async fn start() -> Self {
        let server = Server::start();
        let admin = server.machine_token("admin").await;
        Self {
            server,
            broker: FakeBroker::start(),
            admin,
        }
    }

    async fn printer(&self) -> Watched<'_> {
        Watched::add(&self.server, &self.admin, &self.broker, "P1S", "01P00A1").await
    }
}

/// The print jobs, oldest first.
async fn jobs_of(server: &Server) -> Vec<Value> {
    let query = "SELECT coalesce(json_group_array(json_object(
                     'id', id, 'printer_id', printer_id, 'printer_name', printer_name,
                     'task_id', task_id, 'name', name, 'started_at', started_at,
                     'ended_at', ended_at, 'result', result, 'progress_pct', progress_pct)),
                     '[]')
                 FROM (SELECT * FROM print_job ORDER BY started_at, id)";
    let jobs = server.value(query).await.unwrap();
    serde_json::from_str::<Value>(&jobs)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

/// Wait until there are so many jobs, and the last has this result.
async fn until_job_of(server: &Server, count: usize, result: Option<&str>) -> Vec<Value> {
    eventually("the print jobs", || async {
        let jobs = jobs_of(server).await;
        let last = jobs.last().map(|job| job["result"].clone());
        (jobs.len() == count && last == Some(json!(result))).then_some(jobs)
    })
    .await
}

impl Printing {
    async fn jobs(&self) -> Vec<Value> {
        jobs_of(&self.server).await
    }

    async fn until_job(&self, count: usize, result: Option<&str>) -> Vec<Value> {
        until_job_of(&self.server, count, result).await
    }
}

fn paused() -> Vec<String> {
    capture("p1s-print-paused")
}

fn stopped() -> Vec<String> {
    capture("p1s-print-stopped")
}

#[tokio::test]
async fn a_finished_job_is_recorded_from_start_to_end() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();
    let start = first(&paused, 0, "PREPARE");

    printer.play(&paused[..=start]);
    let [running] = &test.until_job(1, None).await[..] else {
        panic!()
    };
    printer.play(&paused[start + 1..]);
    let [job] = &test.until_job(1, Some("finished")).await[..] else {
        panic!()
    };

    assert_eq!(
        json!([
            job["printer_id"],
            job["printer_name"],
            job["task_id"],
            job["name"]
        ]),
        json!([printer.id, "P1S", PAUSED_TASK, PAUSED_NAME])
    );
    assert_eq!(
        (&running["ended_at"], &running["result"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(job["started_at"], running["started_at"]);
    assert!(
        job["ended_at"].as_str() > job["started_at"].as_str(),
        "{job}"
    );
}

#[tokio::test]
async fn the_finished_job_that_a_capture_begins_with_is_not_recorded() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();

    printer.play(&paused[..first(&paused, 0, "PREPARE")]);
    printer.settled().await;

    assert_eq!(test.jobs().await, Vec::<Value>::new());
}

#[tokio::test]
async fn a_job_stopped_at_the_printer_failed() {
    let test = Printing::start().await;
    let printer = test.printer().await;

    printer.play(&stopped());

    let [job] = &test.until_job(1, Some("failed")).await[..] else {
        panic!()
    };
    assert_eq!(job["name"], STOPPED_NAME);
}

/// NaN, Infinity and numbers too large for a float are read as JSON: no field that is read takes
/// a float, so they are as if they weren't there.
#[tokio::test]
async fn a_report_with_numbers_that_are_not_numbers_is_read() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let odd = r#"{"print": {"nozzle_temper": NaN, "bed_temper": Infinity, "cooling_fan_speed": -Infinity, "fan_gear": 1e400, "#;
    let add_odd = |line: &String| line.replacen(r#"{"print": {"#, odd, 1);
    let stopped: Vec<String> = stopped().iter().map(add_odd).collect();
    assert!(stopped.iter().all(|line| line.starts_with(odd)));

    printer.play(&stopped);

    let [job] = &test.until_job(1, Some("failed")).await[..] else {
        panic!()
    };
    assert_eq!(job["name"], STOPPED_NAME);
}

#[tokio::test]
async fn pausing_changes_only_the_live_state() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();
    let pause = first(&paused, 0, "PAUSE");

    printer.play(&paused[..=pause]);
    printer.settled().await;
    let before = test.jobs().await;
    assert_eq!(printer.live().await["state"], "paused");

    printer.play(&paused[pause + 1..pause + 3]);
    printer.settled().await;

    assert_eq!(printer.live().await["state"], "printing");
    assert_eq!(test.jobs().await, before);
    assert_eq!(before[0]["result"], Value::Null);
}

#[tokio::test]
async fn the_slots_that_a_job_used_are_kept_with_the_spools_in_them() {
    let test = Printing::start().await;
    let printer = test.printer().await;

    printer.play(&paused());
    test.until_job(1, Some("finished")).await;

    let slots = "SELECT group_concat(ams_index || '/' || tray_index || ' ' || tray_uid, ', ')
                 FROM print_job_slot JOIN spool ON spool.id = spool_id";
    let slots = test.server.value(slots).await;
    let expected = format!("0/0 {}", hex_uid("redacted-29d0bfe171c7"));
    assert_eq!(slots, Some(expected));
}

#[tokio::test]
async fn two_jobs_in_a_row_are_two_jobs() {
    let test = Printing::start().await;
    let printer = test.printer().await;

    printer.play(&paused());
    printer.play(&stopped());

    let jobs = test.until_job(2, Some("failed")).await;
    let seen: Vec<Value> = jobs
        .iter()
        .map(|job| json!([job["task_id"], job["result"]]))
        .collect();
    assert_eq!(
        seen,
        [
            json!([PAUSED_TASK, "finished"]),
            json!([STOPPED_TASK, "failed"])
        ]
    );
}

#[tokio::test]
async fn a_job_replaced_without_an_end_ended_unseen() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let (paused, stopped) = (paused(), stopped());
    let middle = first(&paused, 0, "PREPARE") + 30;
    let next = first(&stopped, 0, "PREPARE");

    printer.play(&paused[..middle]);
    test.until_job(1, None).await;
    printer.play(&stopped[next - 1..]);

    let jobs = test.until_job(2, Some("failed")).await;
    assert_eq!(
        json!([jobs[0]["task_id"], jobs[0]["result"], jobs[1]["task_id"]]),
        json!([PAUSED_TASK, "end_not_seen", STOPPED_TASK])
    );
    assert!(jobs[0]["ended_at"].as_str() <= jobs[1]["started_at"].as_str());
}

#[tokio::test]
async fn a_job_that_ended_while_nobody_listened_ends_when_the_printer_is_heard_again() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();
    let start = first(&paused, 0, "PREPARE");
    let finish = first(&paused, start + 1, "FINISH");
    printer.play(&paused[..start + 30]);
    test.until_job(1, None).await;
    let id = printer.id;
    let (server, broker) = (test.server, test.broker);

    let server = server.start_again(&[]);
    let printer = Watched::listened(&server, &broker, id, "01P00A1").await;
    // The full report after the job finished.
    printer.play(&paused[finish + 1..]);

    let [job] = &until_job_of(&server, 1, Some("finished")).await[..] else {
        panic!()
    };
    assert!(job["ended_at"].as_str() > job["started_at"].as_str());
}

#[tokio::test]
async fn a_job_heard_again_after_a_restart_is_the_same_job() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();
    let middle = first(&paused, 0, "PREPARE") + 30;
    printer.play(&paused[..middle]);
    let [before] = &test.until_job(1, None).await[..] else {
        panic!()
    };
    let before = before.clone();
    let id = printer.id;
    let (server, broker) = (test.server, test.broker);

    let server = server.start_again(&[]);
    let printer = Watched::listened(&server, &broker, id, "01P00A1").await;
    printer.play(&paused[middle..]);

    let [job] = &until_job_of(&server, 1, Some("finished")).await[..] else {
        panic!()
    };
    assert_eq!(
        (&job["id"], &job["started_at"]),
        (&before["id"], &before["started_at"])
    );
}

#[tokio::test]
async fn removing_a_printer_keeps_its_jobs_with_its_name() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    printer.play(&paused());
    test.until_job(1, Some("finished")).await;

    let path = format!("/api/v1/printers/{}", printer.id);
    let remove = test.server.request(reqwest::Method::DELETE, &path);
    let removed = send(remove.bearer_auth(&test.admin)).await;

    assert_eq!(removed.status, 204);
    let [job] = &test.jobs().await[..] else {
        panic!()
    };
    assert_eq!(
        (&job["printer_id"], &job["printer_name"]),
        (&Value::Null, &json!("P1S"))
    );
}

#[tokio::test]
async fn the_live_state_follows_the_reports() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();
    let layer_18 = first_with(&paused, "layer_num", 18);

    printer.play(&paused[..=layer_18]);

    eventually("layer 18", || async {
        (printer.live().await["layer"] == 18).then_some(())
    })
    .await;
    let job = test.until_job(1, None).await[0]["id"].clone();
    let mut live = printer.live().await;
    assert_eq!(live["id"], job);
    live["id"] = json!("job");
    assert_json_snapshot!(live);
}

#[tokio::test]
async fn progress_is_not_shown_before_the_first_layer() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();
    let start = first(&paused, 0, "PREPARE");
    let layer_1 = first_with(&paused, "layer_num", 1);

    printer.play(&paused[..=start]);
    printer.settled().await;
    let preparing = printer.live().await;
    // The printer's percent climbs to 60 before layer 1.
    printer.play(&paused[start + 1..layer_1]);
    printer.settled().await;
    let printing = printer.live().await;
    printer.play(&paused[layer_1..=layer_1]);
    printer.settled().await;
    let first_layer = printer.live().await;

    let seen: Vec<Value> = [preparing, printing, first_layer]
        .iter()
        .map(|live| json!([live["state"], live["percent"]]))
        .collect();
    assert_eq!(
        seen,
        [
            json!(["preparing", null]),
            json!(["printing", null]),
            json!(["printing", 62])
        ]
    );
}

#[tokio::test]
async fn printer_status_gives_each_printer_with_its_job_and_slots() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    // Another, which has never reported, listed first by its name.
    test.server
        .sql("INSERT INTO printer (name, serial, host) VALUES ('A1 mini', 'OTHER', '192.0.2.1')")
        .await;
    let paused = paused();
    let layer_18 = first_with(&paused, "layer_num", 18);
    printer.play(&paused[..=layer_18]);
    eventually("layer 18", || async {
        (printer.live().await["layer"] == 18).then_some(())
    })
    .await;
    let editor = test.server.machine_token("editor").await;

    let status = send(test.server.get(STATUS).bearer_auth(&editor)).await;
    let current = send(test.server.get(CURRENT_JOBS).bearer_auth(&editor)).await;

    assert_eq!((status.status, current.status), (200, 200));
    let hide = ["id", "last_report_at", "updated_at"];
    assert_json_snapshot!("status", status.json_without(&hide));
    assert_json_snapshot!("current_jobs", current.json_without(&hide));
}

#[tokio::test]
async fn a_printer_that_went_quiet_still_shows_its_job() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();
    printer.play(&paused[..first_with(&paused, "layer_num", 18)]);
    printer.settled().await;
    test.server
        .sql("UPDATE printer SET last_report_at = '2026-11-01 09:00:00.000000'")
        .await;

    let editor = test.server.machine_token("editor").await;
    let answer = send(test.server.get(CURRENT_JOBS).bearer_auth(&editor)).await;

    let shown = &answer.json()[0];
    assert_eq!(
        json!([
            shown["online"],
            shown["last_report_at"],
            shown["current_job"]["state"]
        ]),
        json!([false, "2026-11-01T09:00:00Z", "printing"])
    );
}

#[tokio::test]
async fn a_printer_with_no_job_heard_has_none() {
    let server = Server::start();
    server
        .sql("INSERT INTO printer (name, serial, host) VALUES ('X1C', 'S2', 'h'), ('A1 mini', 'S1', 'h')")
        .await;
    let editor = server.machine_token("editor").await;

    let answer = send(server.get(CURRENT_JOBS).bearer_auth(&editor)).await;

    assert_json_snapshot!(answer.json_without(&["id"]));
}

#[tokio::test]
async fn editors_and_admins_read_the_printers_live_and_viewers_do_not() {
    let server = Server::start();
    server
        .sql("INSERT INTO printer (name, serial, host) VALUES ('P1S', 'S1', 'h')")
        .await;
    let mut seen = Vec::new();
    for role in ["viewer", "editor", "admin"] {
        let token = server.machine_token(role).await;
        for path in [CURRENT_JOBS, STATUS] {
            let answer = send(server.get(path).bearer_auth(&token)).await;
            seen.push(format!("{role} {path}: {}", answer.status));
        }
    }
    let viewer = send(server.get(STATUS).bearer_auth("rcm_viewer-token")).await;
    seen.push(format!("viewer: {}", viewer.text));

    assert_json_snapshot!(seen);
}

#[tokio::test]
async fn a_machine_token_reads_printer_status_only_from_the_lan() {
    let server = Server::start_with(&[("TRUSTED_NETWORKS", "10.0.0.0/8")]);
    let editor = server.machine_token("editor").await;

    let answer = send(server.get(STATUS).bearer_auth(&editor)).await;

    assert_eq!(answer.status, 403, "{}", answer.text);
    assert_json_snapshot!(answer.json());
}

#[tokio::test]
async fn the_request_of_a_job_is_named_once_it_is_recorded() {
    let test = Printing::start().await;
    let printer = test.printer().await;
    let paused = paused();
    let start = first(&paused, 0, "PREPARE");

    printer.play(&paused[..start]);
    printer.settled().await;
    // The job that the capture begins with was never recorded.
    assert_eq!(printer.live().await["id"], Value::Null);

    printer.play(&paused[start..=start]);
    test.until_job(1, None).await;
    printer.settled().await;

    let job = test.jobs().await[0]["id"].clone();
    assert_eq!(printer.live().await["id"], job);
    until_stored(&test.server, "SELECT count(*) FROM print_job", "1").await;
}
