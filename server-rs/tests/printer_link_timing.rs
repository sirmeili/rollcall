//! A printer's link over time: when it asks for a full report, how long it waits before it
//! connects again, how often it saves that the printer was heard, and what it does with a report
//! it can't save. They run in the test's own process, with a clock that the test moves, against
//! the fake printer; what the reports do is in printer_ams.rs and printer_jobs.rs.

mod support;

use std::time::Duration as Wait;

use serde_json::Value;
use support::fake_broker::{ACCESS_CODE, FakeBroker};
use support::in_process::InProcess;
use support::printers::report;
use support::waiting::wait_until;
use time::Duration;

const REPORTS: &str = "device/FAKE01/report";
const REQUESTS: &str = "device/FAKE01/request";
/// Long enough for something that should not happen to show.
const A_MOMENT: Wait = Wait::from_millis(200);
const JUST_UNDER: Duration = Duration::milliseconds(1);
/// What waits besides the link: the hourly sweep of the phones that fail.
const SWEEP: usize = 1;
/// A report that says nothing about the AMS or a job.
const QUIET: &str = r#"{"print": {"command": "push_status", "sequence_id": "1"}}"#;

/// A server whose link to the fake printer in `printers` has started.
async fn linked(printers: &str) -> InProcess {
    let app = InProcess::start_with(&[("PRINTERS", printers)]).await;
    wait_until("the sweep", || app.clock.waiting() == SWEEP).await;
    app.start_printers().await;
    app
}

/// Whether the link waits for a moment to come.
fn link_waits(app: &InProcess) -> bool {
    app.clock.waiting() == SWEEP + 1
}

/// Wait until what `query` gives is something, and changes from `before`.
async fn stored_other_than(app: &InProcess, query: &str, before: Option<&str>) -> String {
    for _ in 0..250 {
        let found = app.value(query).await;
        if found.is_some() && found.as_deref() != before {
            return found.unwrap();
        }
        tokio::time::sleep(Wait::from_millis(20)).await;
    }
    panic!("waited too long for {query}");
}

#[tokio::test]
async fn a_full_report_is_asked_for_on_connecting_and_every_30_minutes() {
    let broker = FakeBroker::start();
    let app = linked(&broker.printers("P1S", "FAKE01")).await;
    broker.wait_for_messages(REQUESTS, 1).await;
    wait_until("the wait for the next", || link_waits(&app)).await;

    app.clock.pass(Duration::minutes(30) - JUST_UNDER);
    tokio::time::sleep(A_MOMENT).await;
    assert_eq!(broker.on(REQUESTS).len(), 1, "too soon");
    app.clock.pass(JUST_UNDER);

    let asked = broker.wait_for_messages(REQUESTS, 2).await;
    for request in asked {
        let request: Value = serde_json::from_str(&request).unwrap();
        assert_eq!(request["pushing"]["command"], "pushall");
    }
}

#[tokio::test]
async fn a_connection_that_fails_is_tried_again_later_each_time_up_to_a_minute() {
    let broker = FakeBroker::start();
    let printers = broker.printers("P1S", "FAKE01");
    let app = linked(&printers.replace(ACCESS_CODE, "wrong-code")).await;
    let tries = || broker.clients().len();
    wait_until("the first try", || tries() == 1).await;

    for (done, seconds) in [1, 2, 4, 8, 16, 32, 60, 60].into_iter().enumerate() {
        wait_until("the wait", || link_waits(&app)).await;
        app.clock.pass(Duration::seconds(seconds) - JUST_UNDER);
        tokio::time::sleep(A_MOMENT).await;
        assert_eq!(tries(), done + 1, "too soon after {seconds} s");
        app.clock.pass(JUST_UNDER);
        wait_until("the next try", || tries() == done + 2).await;
    }
}

#[tokio::test]
async fn a_lost_connection_is_made_again_a_second_later_each_time() {
    let broker = FakeBroker::start();
    let app = linked(&broker.printers("P1S", "FAKE01")).await;

    for connected in 1..=3 {
        broker.wait_for_subscriber(REPORTS).await;
        wait_until("the wait for a report", || link_waits(&app)).await;
        let waits = app.clock.waits();
        broker.hang_up();
        let waiting_again = || app.clock.waits() > waits && link_waits(&app);
        wait_until("the wait to connect again", waiting_again).await;

        app.clock.pass(Duration::seconds(1) - JUST_UNDER);
        tokio::time::sleep(A_MOMENT).await;
        assert_eq!(broker.clients().len(), connected, "too soon");
        app.clock.pass(JUST_UNDER);
        wait_until("the next try", || broker.clients().len() == connected + 1).await;
    }
}

#[tokio::test]
async fn that_the_printer_was_heard_is_saved_at_most_once_a_minute() {
    let broker = FakeBroker::start();
    let app = linked(&broker.printers("P1S", "FAKE01")).await;
    broker.wait_for_subscriber(REPORTS).await;
    let heard = "SELECT last_report_at FROM printer";

    broker.publish(REPORTS, QUIET);
    let first = stored_other_than(&app, heard, None).await;
    app.clock.pass(Duration::seconds(59));
    broker.publish(REPORTS, QUIET);
    tokio::time::sleep(A_MOMENT).await;
    assert_eq!(app.value(heard).await.as_deref(), Some(first.as_str()));
    app.clock.pass(Duration::seconds(1));
    broker.publish(REPORTS, QUIET);

    let second = stored_other_than(&app, heard, Some(&first)).await;
    assert!(second > first, "{first} {second}");
}

#[tokio::test]
async fn a_report_that_cannot_be_saved_is_skipped_and_the_link_carries_on() {
    let broker = FakeBroker::start();
    let app = linked(&broker.printers("P1S", "FAKE01")).await;
    broker.wait_for_subscriber(REPORTS).await;
    app.sql(
        "CREATE TRIGGER full BEFORE INSERT ON printer_slot
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
    )
    .await;

    broker.publish(REPORTS, &report("pushall.json"));
    tokio::time::sleep(A_MOMENT).await;
    let slots = "SELECT CAST(count(*) AS TEXT) FROM printer_slot";
    assert_eq!(app.value(slots).await.as_deref(), Some("0"));
    app.sql("DROP TRIGGER full").await;
    broker.publish(REPORTS, "not a report");
    broker.publish(REPORTS, &report("remain-delta.json"));

    assert_eq!(stored_other_than(&app, slots, Some("0")).await, "4");
    assert_eq!(broker.clients().len(), 1);
}

#[tokio::test]
async fn a_pinned_certificate_is_checked_as_it_connects_without_looking_first() {
    let broker = FakeBroker::start();
    let app = linked(&broker.printers("P1S", "FAKE01")).await;
    broker.wait_for_subscriber(REPORTS).await;
    // One look at the certificate to pin it, and the connection.
    assert_eq!(broker.connections(), 2);

    app.reload_printer(1).await;

    wait_until("the new link", || broker.clients().len() == 2).await;
    assert_eq!(broker.connections(), 3);
}

#[tokio::test]
async fn a_stopped_link_never_connects_again() {
    let broker = FakeBroker::start();
    let app = linked(&broker.printers("P1S", "FAKE01")).await;
    broker.wait_for_subscriber(REPORTS).await;

    app.stop_printers().await;

    assert_eq!(app.clock.waiting(), SWEEP);
    app.clock.pass(Duration::minutes(2));
    tokio::time::sleep(A_MOMENT).await;
    assert_eq!(broker.clients().len(), 1);
}
