//! Marking a print request Next to print on a printer, and setting how many print jobs it takes.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use serde_json::{Value, json};
use support::requests::{Desk, PRINTING, QUEUED, STATUSES, WAITING};
use support::shelf::{done, refused, told};

/// Request 1 is Queued, and holds 300 g of spool 1 and 101 g of spool 2.
async fn queued() -> Desk {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.approved(id, &[401]).await;
    desk
}

/// A print job of a request's first attempt that has finished.
async fn finished(desk: &Desk, job: i64, request: i64) {
    desk.sql(format!(
        "INSERT INTO print_job (id, printer_name, task_id, started_at, ended_at, result)
         VALUES ({job}, 'P1S', 't{job}', '2026-11-05 08:00:00.000000',
                 '2026-11-05 09:00:00.000000', 'finished');
         INSERT INTO request_print_job (print_job_id, request_id, attempt)
         VALUES ({job}, {request}, 1)"
    ))
    .await;
}

async fn mark(desk: &Desk, id: i64, body: Value) -> support::answer::Answer {
    let path = format!("/{id}/next-to-print");
    desk.ask(&desk.editor, Method::POST, &path, &body).await
}

async fn count(desk: &Desk, id: i64, from: &str, jobs: i64) -> support::answer::Answer {
    let body = json!({"from_status": from, "job_count": jobs});
    let path = format!("/{id}/job-count");
    desk.ask(&desk.editor, Method::PUT, &path, &body).await
}

/// The history since the request was queued, the job count, the marks, and each hold's share.
async fn state(desk: &Desk, id: i64) -> String {
    let request = desk.seen(&desk.editor, id).await;
    let history = request["history"].as_array().unwrap().iter().rev();
    let history = history.filter(|entry| entry["kind"] != "submitted");
    let history = history.map(|entry| {
        let (from, to) = (&entry["from_value"], &entry["to_value"]);
        let who = entry["username"].as_str().unwrap_or("-");
        format!(
            "\n    {} by {who}: {from} -> {to}",
            entry["kind"].as_str().unwrap()
        )
    });
    let shares = "SELECT coalesce(group_concat(hold_id || ': ' || grams, ', '), '')
                  FROM hold_share";
    format!(
        "  {}, {} jobs, marks {}, shares {}{}\n",
        request["status"].as_str().unwrap(),
        request["job_count"],
        request["next_to_print"],
        desk.shelf.server.value(shares).await.unwrap(),
        history.collect::<String>()
    )
}

// --- Marking -----------------------------------------------------------------------------------

/// Each printer has one mark. A request may be next on several.
#[tokio::test]
async fn a_request_is_marked_on_a_printer() {
    let desk = queued().await;
    let second = desk.submitted(json!({"title": "Second"})).await;
    desk.approved(second, &[10]).await;
    let mut said = String::new();
    for (request, printer, jobs) in [
        (1, 2, json!(null)),
        (1, 1, json!(3)),
        (1, 1, json!(3)),
        (1, 1, json!(4)),
        (1, 1, json!(null)),
        (second, 1, json!(2)),
    ] {
        let body = json!({"from_status": QUEUED, "printer_id": printer, "job_count": jobs});
        said += &format!("{request} on {printer}, {jobs} jobs\n");
        done(mark(&desk, request, body).await);
        said += &state(&desk, 1).await;
    }
    said += "The second\n";
    said += &state(&desk, second).await;
    assert_snapshot!(said + &desk.stored().await);
}

#[tokio::test]
async fn a_mark_can_be_refused() {
    let desk = queued().await;
    let mut said = String::new();
    let good = json!({"from_status": QUEUED, "printer_id": 1});
    for (change, value) in [
        ("from_status", json!(WAITING)),
        ("printer_id", json!(9)),
        ("job_count", json!(0)),
        ("job_count", json!(1001)),
        ("job_count", json!(10_001)),
        ("job_count", json!(-1)),
        ("job_count", json!("x")),
        ("printer_id", json!(null)),
        ("more", json!(1)),
    ] {
        let mut body = good.clone();
        body[change] = value;
        said += &told(&body, &mark(&desk, 1, body.clone()).await);
    }
    said += &told("no body", &mark(&desk, 1, json!({})).await);
    // Both are wrong: the printer is told first.
    let body = json!({"from_status": QUEUED, "printer_id": 9, "job_count": 0});
    said += &told(&body, &mark(&desk, 1, body.clone()).await);
    finished(&desk, 1, 1).await;
    finished(&desk, 2, 1).await;
    for jobs in [json!(null), json!(2), json!(3)] {
        let body = json!({"from_status": QUEUED, "printer_id": 1, "job_count": jobs});
        said += &told(&body, &mark(&desk, 1, body.clone()).await);
    }
    assert_snapshot!(said);
}

/// Queued, or waiting for more filament after a print job.
#[tokio::test]
async fn a_request_is_marked_only_when_it_is_ready() {
    let desk = queued().await;
    let mut said = String::new();
    for jobs in [0, 1] {
        if jobs == 1 {
            finished(&desk, 1, 1).await;
            said += "after a print job\n";
        }
        for status in STATUSES {
            desk.put_in(1, status).await;
            let body = json!({"from_status": status, "printer_id": 1, "job_count": 5});
            let answer = mark(&desk, 1, body).await;
            let why = match answer.status {
                200 => String::new(),
                _ => refused(&answer).1,
            };
            said += &format!("{status}: {} {why}\n", answer.status);
        }
    }
    assert_snapshot!(said);
}

// --- The job count -----------------------------------------------------------------------------

/// Each hold's share is what one of the jobs that are left takes of it.
#[tokio::test]
async fn the_job_count_is_set_while_a_request_is_printed() {
    let desk = queued().await;
    let mut said = String::new();
    for jobs in [4, 4, 1000, 0, 1001, 10_001] {
        let answer = count(&desk, 1, QUEUED, jobs).await;
        if answer.status == 200 {
            said += &format!("{jobs}\n{}", state(&desk, 1).await);
        } else {
            said += &told(jobs, &answer);
        }
    }
    finished(&desk, 1, 1).await;
    done(count(&desk, 1, QUEUED, 3).await);
    said += &format!("3, one finished\n{}", state(&desk, 1).await);
    for status in STATUSES {
        desk.put_in(1, status).await;
        let answer = count(&desk, 1, status, 5).await;
        let why = match answer.status {
            200 => String::new(),
            _ => refused(&answer).1,
        };
        said += &format!("{status}: {} {why}\n", answer.status);
    }
    said += &told("stale", &count(&desk, 1, QUEUED, 5).await);
    let body = json!({"from_status": "x", "job_count": null});
    let answer = desk.ask(&desk.editor, Method::PUT, "/x/job-count", &body);
    said += &told(body.clone(), &answer.await);
    assert_snapshot!(said);
}

/// No more jobs than have finished: it is Done.
#[tokio::test]
async fn a_job_count_that_is_reached_moves_the_request_to_done() {
    let mut said = String::new();
    for (from, jobs) in [(PRINTING, 2), (QUEUED, 1), (WAITING, 2)] {
        let desk = queued().await;
        done(count(&desk, 1, QUEUED, 5).await);
        done(
            mark(
                &desk,
                1,
                json!({"from_status": QUEUED, "printer_id": 1, "job_count": 5}),
            )
            .await,
        );
        finished(&desk, 1, 1).await;
        finished(&desk, 2, 1).await;
        desk.put_in(1, from).await;

        done(count(&desk, 1, from, jobs).await);

        said += &format!("{from}, {jobs}\n{}", state(&desk, 1).await);
        said += &format!("    {}\n", desk.holds().await);
    }
    assert_snapshot!(said);
}
