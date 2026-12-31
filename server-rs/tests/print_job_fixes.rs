//! What people fix about print jobs afterwards: linking one to a request, unlinking it, and
//! correcting how it ended. The request then goes where its print jobs put it.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::json;
use support::answer::{Answer, send, send_together};
use support::fake_mail::FakeMail;
use support::print_jobs::{
    PRINT_JOBS, RUNNING, about_job, correct, link, print_job, queued, queued_on, reached,
    set_count, state, unlink, use_grams,
};
use support::requests::{
    DONE, Desk, FAILED, PRINTING, QUEUED, REQUESTS, STATUSES, WAITING, request,
};
use support::server::Server;
use support::shelf::{done, refused, told};
use support::waiting::wait_until;

const FINISHED: &str = "finished";
const END_NOT_SEEN: &str = "end_not_seen";

/// The status, and why not.
fn short(answer: &Answer) -> String {
    if answer.status < 300 {
        return answer.status.to_string();
    }
    let (status, why) = refused(answer);
    format!("{status} {why}")
}

async fn mark(desk: &Desk, id: i64, jobs: i64) {
    let body = json!({"from_status": QUEUED, "printer_id": 1, "job_count": jobs});
    let path = format!("/{id}/next-to-print");
    done(desk.ask(&desk.editor, Method::POST, &path, &body).await);
}

// --- Linking -----------------------------------------------------------------------------------

/// The answer is the request as the caller now sees it.
#[tokio::test]
async fn a_print_job_is_linked_to_a_request() {
    let desk = queued(2).await;
    print_job(&desk, 1, FINISHED, &[(1, None), (2, Some(12))]).await;

    let answer = link(&desk, 1, QUEUED, 1).await;

    assert_eq!(answer.status, 200, "{}", answer.text);
    assert_json_snapshot!(answer.json_without(&["created_at", "updated_at", "at"]));
}

/// A job counts as if it had been linked when it started.
#[tokio::test]
async fn a_linked_print_job_counts_by_how_it_ended() {
    let mut said = String::new();
    for (status, result, jobs) in [
        (QUEUED, FINISHED, 2),
        (QUEUED, FINISHED, 1),
        (QUEUED, FAILED, 1),
        (QUEUED, END_NOT_SEEN, 1),
        (QUEUED, RUNNING, 1),
        (WAITING, FINISHED, 2),
        (WAITING, FINISHED, 1),
        (WAITING, FAILED, 2),
        (WAITING, RUNNING, 2),
    ] {
        let desk = queued(jobs).await;
        mark(&desk, 1, jobs).await;
        desk.put_in(1, status).await;
        print_job(&desk, 1, result, &[(1, None)]).await;
        reached(&desk, 1, 50).await;

        done(link(&desk, 1, status, 1).await);

        said += &format!("{status}, {jobs} jobs, linked one: {result}\n");
        said += &state(&desk, 1).await;
    }
    assert_snapshot!(said);
}

/// The last ones take what is left, so rounding leaves nothing behind.
#[tokio::test]
async fn each_finished_print_job_takes_its_share_of_the_holds() {
    let desk = queued(3).await;
    let mut said = state(&desk, 1).await;
    for job in 1..=3 {
        print_job(&desk, job, FINISHED, &[(1, None)]).await;
        done(link(&desk, 1, QUEUED, job).await);
        said += &state(&desk, 1).await;
    }
    assert_snapshot!(said);
}

/// Such as one that was made by hand. Its share is what is held, over the jobs still to print.
#[tokio::test]
async fn a_hold_without_a_share_gets_one() {
    let desk = queued(4).await;
    for job in 1..=3 {
        print_job(&desk, job, FINISHED, &[(1, None)]).await;
    }
    done(link(&desk, 1, QUEUED, 1).await);
    let body = json!({"from_status": QUEUED, "spool_id": 1, "grams": 100});
    done(
        desk.ask(&desk.admin, Method::PUT, "/1/holds/1", &body)
            .await,
    );
    let mut said = state(&desk, 1).await;
    done(link(&desk, 1, QUEUED, 2).await);
    said += &state(&desk, 1).await;
    desk.sql("DELETE FROM hold_share").await;
    done(link(&desk, 1, QUEUED, 3).await);
    said += &state(&desk, 1).await;
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_print_job_is_linked_only_to_a_request_that_is_ready_to_print() {
    let desk = queued(5).await;
    print_job(&desk, 1, FAILED, &[]).await;
    let mut said = String::new();
    for status in STATUSES {
        desk.put_in(1, status).await;
        said += &format!("{status}: {}\n", short(&link(&desk, 1, status, 1).await));
        desk.sql("DELETE FROM request_print_job").await;
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn linking_can_be_refused() {
    let desk = queued(5).await;
    let second = desk.submitted(json!({"title": "Second"})).await;
    desk.approved(second, &[10]).await;
    for job in 1..=2 {
        print_job(&desk, job, FINISHED, &[]).await;
    }
    done(link(&desk, second, QUEUED, 1).await);
    let before = desk.stored().await;
    let mut said = String::new();
    // Of several mistakes the first of these is told.
    said += &told("no request", &link(&desk, 99, WAITING, 99).await);
    said += &told("stale", &link(&desk, 1, "approved", 99).await);
    said += &told("no job", &link(&desk, 1, QUEUED, 99).await);
    said += &told("another's", &link(&desk, 1, QUEUED, 1).await);
    done(link(&desk, 1, QUEUED, 2).await);
    said += &told("its own", &link(&desk, 1, QUEUED, 2).await);
    done(unlink(&desk, 1, QUEUED, 2).await);
    for body in [
        json!({}),
        json!({"from_status": "x", "print_job_id": "x", "more": 1}),
        json!({"from_status": null, "print_job_id": null}),
        json!({"from_status": QUEUED, "print_job_id": 1.5}),
    ] {
        let answer = desk
            .ask(&desk.editor, Method::POST, "/x/print-jobs", &body)
            .await;
        said += &told(&body, &answer);
    }
    assert_snapshot!(said);
    let count = |text: &str| text.matches("job_linked").count();
    assert_eq!(count(&desk.stored().await), count(&before) + 1);
}

/// A request's print jobs are in the collection of their request.
#[tokio::test]
async fn linking_takes_a_print_job_out_of_its_collection() {
    let desk = queued(5).await;
    print_job(&desk, 1, FINISHED, &[]).await;
    print_job(&desk, 2, FINISHED, &[]).await;
    desk.sql(
        "INSERT INTO collection (id, name, owner_id, created_at)
         VALUES (1, 'Gifts', 3, '2026-11-01 08:00:00.000000');
         INSERT INTO collection_print_job (print_job_id, collection_id, put_in_at) VALUES
             (1, 1, '2026-11-06 08:00:00.000000'), (2, 1, '2026-11-06 08:00:00.000000')",
    )
    .await;

    done(link(&desk, 1, QUEUED, 1).await);

    let stored = desk.shelf.stored(&["collection_print_job"]).await;
    assert_snapshot!(stored);
}

/// Two people at the same moment: one links it, and the other is told. The Python server answered
/// the other with an internal error.
#[tokio::test]
async fn a_print_job_is_linked_once() {
    let desk = queued(5).await;
    print_job(&desk, 1, FINISHED, &[(1, None)]).await;
    let server = &desk.shelf.server;
    let body = json!({"from_status": QUEUED, "print_job_id": 1});
    let requests = (0..5).map(|_| {
        let path = format!("{REQUESTS}/1/print-jobs");
        server.write(Method::POST, &path, &desk.editor).json(&body)
    });

    let statuses = send_together(requests).await;

    assert_eq!(statuses, [200, 409, 409, 409, 409]);
    assert_snapshot!(state(&desk, 1).await);
}

// --- Unlinking ---------------------------------------------------------------------------------

#[tokio::test]
async fn unlinking_gives_back_what_a_print_job_took() {
    let mut said = String::new();
    for result in [FINISHED, FAILED, END_NOT_SEEN, RUNNING] {
        let desk = queued(3).await;
        // Enough for all of them: a spool never has less than nothing.
        desk.sql("UPDATE spool SET grams_left_g = 900 WHERE id = 1")
            .await;
        mark(&desk, 1, 3).await;
        for job in 1..=2 {
            print_job(&desk, job, FINISHED, &[(1, None)]).await;
            done(link(&desk, 1, QUEUED, job).await);
        }
        print_job(&desk, 3, result, &[(1, None), (2, None)]).await;
        reached(&desk, 3, 80).await;
        let before = state(&desk, 1).await;
        let status = done(link(&desk, 1, QUEUED, 3).await)["status"].clone();
        let status = status.as_str().unwrap();
        said += &format!("{result}, {status}\n");
        if status == DONE {
            said += &told("closed", &unlink(&desk, 1, DONE, 3).await);
            continue;
        }

        done(unlink(&desk, 1, status, 3).await);

        let after = state(&desk, 1).await;
        // All but the history is as it was.
        let without_history = |text: &str| text.split("  history").next().unwrap().to_owned();
        assert_eq!(without_history(&after), without_history(&before));
        said += &after;
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn an_unlinked_print_job_is_told_with_the_request() {
    let desk = queued(2).await;
    print_job(&desk, 1, FINISHED, &[(1, None)]).await;
    done(link(&desk, 1, QUEUED, 1).await);

    let answer = unlink(&desk, 1, QUEUED, 1).await;

    let request = answer.json_without(&["at"]);
    let shown = json!([
        request["status"],
        request["progress"],
        request["print_jobs"],
        request["history"]
    ]);
    assert_json_snapshot!(shown);
}

/// What became of the holds since then: let go by hand, gone with their spool, let go because the
/// request was over, or more added to them.
#[tokio::test]
async fn what_was_taken_is_given_back_whatever_became_of_the_holds() {
    let mut said = String::new();
    for what in [
        "changed by hand",
        "emptied",
        "used up",
        "gone unseen",
        "more held",
    ] {
        let desk = queued(2).await;
        print_job(&desk, 1, FINISHED, &[(1, None)]).await;
        done(link(&desk, 1, QUEUED, 1).await);
        match what {
            "changed by hand" => {
                let body = json!({"from_status": QUEUED, "spool_id": 5, "grams": 70});
                let path = "/1/holds/1";
                done(desk.ask(&desk.admin, Method::PUT, path, &body).await);
            }
            "emptied" => {
                let path = "/api/v1/spools/1/events";
                done(desk.shelf.post(path, json!({"action": "empty"})).await);
            }
            "used up" => {
                let body = json!({"grams_left_g": 0});
                let server = &desk.shelf.server;
                let request = server.write(Method::PATCH, "/api/v1/spools/1", &desk.admin);
                done(send(request.json(&body)).await);
            }
            "gone unseen" => {
                desk.sql("UPDATE spool SET state = 'empty', grams_left_g = 0 WHERE id IN (1, 2)")
                    .await;
            }
            _ => {
                let body = json!({"from_status": QUEUED, "spool_id": 2, "grams": 20});
                let path = "/1/choices/1/holds";
                done(desk.ask(&desk.admin, Method::POST, path, &body).await);
            }
        }
        said += &format!("# {what}\n");
        said += &state(&desk, 1).await;
        let status = desk.seen(&desk.editor, 1).await["status"].clone();

        done(unlink(&desk, 1, status.as_str().unwrap(), 1).await);

        said += &state(&desk, 1).await;
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn unlinking_can_be_refused() {
    let desk = queued(5).await;
    let second = desk.submitted(json!({"title": "Second"})).await;
    desk.approved(second, &[10]).await;
    for job in 1..=3 {
        print_job(&desk, job, FAILED, &[]).await;
    }
    done(link(&desk, 1, QUEUED, 1).await);
    done(link(&desk, second, QUEUED, 2).await);
    let mut said = String::new();
    said += &told("no request", &unlink(&desk, 99, WAITING, 99).await);
    said += &told("stale", &unlink(&desk, 1, WAITING, 99).await);
    said += &told("no job", &unlink(&desk, 1, QUEUED, 99).await);
    said += &told("another's", &unlink(&desk, 1, QUEUED, 2).await);
    said += &told("nobody's", &unlink(&desk, 1, QUEUED, 3).await);
    for path in [
        "/x/print-jobs/y",
        "/x/print-jobs/1?from_status=x",
        "/1/print-jobs/1?from_status=printing&from_status=x",
    ] {
        let answer = desk
            .ask(&desk.editor, Method::DELETE, path, &json!({}))
            .await;
        said += &told(path, &answer);
    }
    for status in STATUSES {
        desk.put_in(1, status).await;
        said += &format!("{status}: {}\n", short(&unlink(&desk, 1, status, 1).await));
        desk.sql(
            "INSERT OR IGNORE INTO request_print_job (print_job_id, request_id, attempt)
             VALUES (1, 1, 1)",
        )
        .await;
    }
    assert_snapshot!(said);
}

/// Jobs of an earlier try at printing stay as they are.
#[tokio::test]
async fn only_the_current_attempt_can_be_fixed() {
    let desk = queued(5).await;
    print_job(&desk, 1, FINISHED, &[(1, None)]).await;
    print_job(&desk, 2, FINISHED, &[(1, None)]).await;
    done(link(&desk, 1, QUEUED, 1).await);
    desk.moved(1, QUEUED, PRINTING, json!({})).await;
    desk.moved(1, PRINTING, FAILED, json!({})).await;
    let grams = desk.grams(1, &[200]).await;
    desk.moved(1, FAILED, QUEUED, json!({ "grams": grams }))
        .await;
    set_count(&desk, 1, 2).await;
    let mut said = state(&desk, 1).await;

    said += &told("unlink", &unlink(&desk, 1, QUEUED, 1).await);
    said += &told("correct", &correct(&desk, 1, FAILED).await);
    said += &told("the same", &correct(&desk, 1, FINISHED).await);
    done(link(&desk, 1, QUEUED, 2).await);

    said += &state(&desk, 1).await;
    assert_snapshot!(said);
}

// --- Correcting how a job ended ----------------------------------------------------------------

#[tokio::test]
async fn correcting_a_result_counts_the_request_again() {
    let mut said = String::new();
    for (before, after, jobs) in [
        (FINISHED, FAILED, 3),
        (FAILED, FAILED, 3),
        (FAILED, FINISHED, 3),
        (FAILED, FINISHED, 2),
        (END_NOT_SEEN, FAILED, 2),
        (END_NOT_SEEN, FINISHED, 2),
    ] {
        let desk = queued(jobs).await;
        print_job(&desk, 1, FINISHED, &[(1, None)]).await;
        print_job(&desk, 2, before, &[(1, None)]).await;
        reached(&desk, 2, 33).await;
        done(link(&desk, 1, QUEUED, 1).await);
        done(link(&desk, 1, QUEUED, 2).await);

        let answer = correct(&desk, 2, after).await;

        said += &format!("{before} -> {after}, {jobs} jobs\n");
        said += &told("", &answer);
        said += &state(&desk, 1).await;
    }
    assert_snapshot!(said);
}

/// The request stays Printing, and is Done as soon as enough jobs have finished.
#[tokio::test]
async fn correcting_while_another_job_runs() {
    let desk = queued(2).await;
    for (job, result) in [(1, END_NOT_SEEN), (2, FAILED), (3, RUNNING)] {
        print_job(&desk, job, result, &[(1, None)]).await;
        done(link(&desk, 1, QUEUED, job).await);
    }
    let mut said = String::new();
    for (job, result) in [(1, FINISHED), (1, FAILED), (1, FINISHED), (2, FINISHED)] {
        done(correct(&desk, job, result).await);
        said += &format!("{job} {result}\n{}", state(&desk, 1).await);
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_result_that_belongs_to_no_request_is_corrected_alone() {
    let desk = queued(2).await;
    print_job(&desk, 1, FAILED, &[(1, Some(20)), (2, None)]).await;
    let mut said = String::new();
    for result in [FAILED, FINISHED, FINISHED, FAILED] {
        said += &told(result, &correct(&desk, 1, result).await);
        said += &state(&desk, 1).await;
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn correcting_can_be_refused() {
    let desk = queued(5).await;
    print_job(&desk, 1, FAILED, &[]).await;
    print_job(&desk, 2, RUNNING, &[]).await;
    done(link(&desk, 1, QUEUED, 1).await);
    let mut said = String::new();
    // The result is looked at before the job.
    said += &told("both", &correct(&desk, 99, END_NOT_SEEN).await);
    said += &told("no job", &correct(&desk, 99, FINISHED).await);
    said += &told("running", &correct(&desk, 2, FINISHED).await);
    for body in [
        json!({}),
        json!({"result": "x", "more": 1}),
        json!({"result": null}),
    ] {
        let answer = about_job(&desk, &desk.editor, "/x/result", &body).await;
        said += &told(&body, &answer);
    }
    for status in STATUSES {
        desk.put_in(1, status).await;
        said += &format!("{status}: {}\n", short(&correct(&desk, 1, FAILED).await));
    }
    assert_snapshot!(said);
}

// --- What a job used ---------------------------------------------------------------------------

/// Its share of what the request holds of a spool's product, over the spools of that product. A
/// job that failed used as much of that as it had printed.
#[tokio::test]
async fn a_linked_print_job_has_an_estimate_for_each_spool() {
    let mut said = String::new();
    for (what, result, percent, spools) in [
        ("one spool", FINISHED, None, &[(2, None)][..]),
        (
            "two of the product",
            FINISHED,
            None,
            &[(1, None), (2, None)],
        ),
        ("measured", FINISHED, None, &[(1, Some(-20)), (2, Some(12))]),
        (
            "other products",
            FINISHED,
            None,
            &[(3, None), (4, None), (5, Some(7))],
        ),
        ("half way", FAILED, Some(50), &[(1, None), (2, None)]),
        ("at the start", FAILED, Some(0), &[(1, None)]),
        (
            "nobody knows how far",
            END_NOT_SEEN,
            None,
            &[(1, None), (2, Some(9))],
        ),
        ("far", END_NOT_SEEN, Some(99), &[(1, None)]),
    ] {
        let desk = queued(3).await;
        print_job(&desk, 1, result, spools).await;
        if let Some(percent) = percent {
            reached(&desk, 1, percent).await;
        }
        done(link(&desk, 1, QUEUED, 1).await);
        said += &format!("{what}\n{}", state(&desk, 1).await);
        done(unlink(&desk, 1, QUEUED, 1).await);
        said += &format!("unlinked\n{}", state(&desk, 1).await);
    }
    assert_snapshot!(said);
}

/// Never below nothing, nor above what the spool had when it was new.
#[tokio::test]
async fn the_grams_left_stay_within_the_spool() {
    let desk = queued(1).await;
    desk.sql("UPDATE spool SET grams_left_g = 30 WHERE id = 5")
        .await;
    print_job(&desk, 1, FINISHED, &[(5, None), (3, None)]).await;
    let mut said = String::new();
    for (spool, grams) in [
        (5, 100),
        (5, 90),
        (5, 0),
        (5, 10_000),
        (5, 0),
        (3, 40),
        (3, 0),
    ] {
        said += &told(
            format!("{grams} g of {spool}"),
            &use_grams(&desk, 1, spool, grams).await,
        );
        said += &state(&desk, 1).await;
    }
    assert_snapshot!(said);
}

/// It counts instead of the other figures, also after the job is linked, unlinked or corrected.
#[tokio::test]
async fn grams_set_by_hand_stay() {
    let desk = queued(3).await;
    print_job(&desk, 1, FINISHED, &[(1, None), (2, Some(12))]).await;
    let mut said = String::new();
    done(use_grams(&desk, 1, 1, 44).await);
    done(use_grams(&desk, 1, 2, 55).await);
    said += &state(&desk, 1).await;
    done(link(&desk, 1, QUEUED, 1).await);
    said += &state(&desk, 1).await;
    done(correct(&desk, 1, FAILED).await);
    said += &state(&desk, 1).await;
    done(unlink(&desk, 1, QUEUED, 1).await);
    said += &state(&desk, 1).await;
    let body = json!({ "grams": 45 });
    let answer = about_job(&desk, &desk.admin, "/1/usage/1", &body).await;
    said += &told("by an Admin", &answer);
    assert_snapshot!(said);
}

/// The same spool in two slots: the first counts.
#[tokio::test]
async fn a_spool_that_was_in_two_slots_is_corrected_in_the_first() {
    let desk = queued(3).await;
    print_job(&desk, 1, FINISHED, &[(5, None), (1, None), (1, None)]).await;
    done(use_grams(&desk, 1, 1, 44).await);
    assert_snapshot!(state(&desk, 1).await);
}

#[tokio::test]
async fn setting_grams_can_be_refused() {
    let desk = queued(1).await;
    print_job(&desk, 1, FINISHED, &[(1, None)]).await;
    print_job(&desk, 2, RUNNING, &[(1, None)]).await;
    let mut said = String::new();
    // Of several mistakes the first of these is told.
    said += &told("no job", &use_grams(&desk, 99, 1, -1).await);
    said += &told("another spool", &use_grams(&desk, 2, 2, -1).await);
    said += &told("running", &use_grams(&desk, 2, 1, -1).await);
    for grams in [-1, 10_001] {
        said += &told(grams, &use_grams(&desk, 1, 1, grams).await);
    }
    for body in [
        json!({}),
        json!({"grams": "x", "more": 1}),
        json!({"grams": null}),
        json!({"grams": 1.5}),
        json!({"grams": "7"}),
    ] {
        said += &told(
            &body,
            &about_job(&desk, &desk.editor, "/1/usage/1", &body).await,
        );
    }
    let answer = about_job(&desk, &desk.editor, "/x/usage/y", &json!({})).await;
    said += &told("no numbers", &answer);
    assert_snapshot!(said);
}

// --- Other requests ----------------------------------------------------------------------------

/// Grams that come or go are news for the requests that wait for filament, in the same change.
#[tokio::test]
async fn other_requests_react_to_what_a_print_job_took() {
    let desk = queued(2).await;
    let waits = desk.submitted(json!({"title": "Waits"})).await;
    // Of the 1300 g, 401 are held.
    desk.approved(waits, &[1000]).await;
    let mut said = String::new();
    let mut tell = async |what: &str| {
        said += &format!(
            "# {what}\n{}{}",
            state(&desk, 1).await,
            state(&desk, waits).await
        );
    };
    tell("before").await;
    print_job(&desk, 1, FINISHED, &[(5, None)]).await;
    done(link(&desk, 1, QUEUED, 1).await);
    tell("linked").await;
    done(unlink(&desk, 1, QUEUED, 1).await);
    tell("unlinked").await;
    done(link(&desk, 1, QUEUED, 1).await);
    done(correct(&desk, 1, FAILED).await);
    tell("corrected").await;
    print_job(&desk, 2, FINISHED, &[(1, None)]).await;
    done(use_grams(&desk, 2, 1, 300).await);
    tell("used").await;
    done(use_grams(&desk, 2, 1, 0).await);
    tell("not used after all").await;
    assert_snapshot!(said);
}

/// With less filament than it holds, a request waits for more between its print jobs. It holds
/// more if there is any.
#[tokio::test]
async fn a_request_between_print_jobs_may_have_to_wait() {
    let mut said = String::new();
    for (what, sql) in [
        (
            "there is more",
            "UPDATE spool SET grams_left_g = 100 WHERE id = 1",
        ),
        (
            "there is no more",
            "UPDATE spool SET grams_left_g = 50 WHERE id IN (1, 2)",
        ),
        (
            "a filament without grams",
            "INSERT INTO filament_choice (request_id, position, product_id, note)
             VALUES (1, 1, 2, '')",
        ),
        (
            "a color without a product",
            "UPDATE filament_choice SET product_id = NULL, catalog_uuid = 'whisper',
                    catalog_line = 'x', catalog_name = 'x', catalog_hexes = '[]';
             UPDATE spool SET grams_left_g = 100 WHERE id = 1",
        ),
    ] {
        let desk = queued(3).await;
        print_job(&desk, 1, RUNNING, &[(5, None)]).await;
        print_job(&desk, 2, FAILED, &[(5, None)]).await;
        done(link(&desk, 1, QUEUED, 1).await);
        desk.sql(sql).await;
        said += &format!("# {what}\n{}", state(&desk, 1).await);

        done(unlink(&desk, 1, PRINTING, 1).await);
        said += &state(&desk, 1).await;

        let status = desk.seen(&desk.editor, 1).await["status"].clone();
        done(link(&desk, 1, status.as_str().unwrap(), 2).await);
        said += &state(&desk, 1).await;
    }
    assert_snapshot!(said);
}

/// Filament goes to requests in the order of the list, also while one of them is printing.
#[tokio::test]
async fn a_request_keeps_its_place_between_print_jobs() {
    let mut said = String::new();
    for priority in ["urgent", "no_rush"] {
        let desk = Desk::new().await;
        let first = desk.submitted(request(json!({}))).await;
        desk.approved(first, &[1300]).await;
        set_count(&desk, first, 2).await;
        print_job(&desk, 1, RUNNING, &[]).await;
        done(link(&desk, first, QUEUED, 1).await);
        let second = desk.submitted(json!({"priority": priority})).await;
        desk.approved(second, &[200]).await;
        // More is held than is left.
        desk.sql(format!(
            "INSERT INTO spool_hold (spool_id, grams, holder_type, holder_id, created_at)
             VALUES (2, 200, 'filament_choice', {second}, '2026-11-05 08:00:00.000000');
             UPDATE print_request SET status = 'queued' WHERE id = {second}"
        ))
        .await;

        done(unlink(&desk, first, PRINTING, 1).await);

        said += &format!("# the other is {priority}\n");
        said += &format!(
            "{}{}",
            state(&desk, first).await,
            state(&desk, second).await
        );
    }
    assert_snapshot!(said);
}

// --- What people are told ----------------------------------------------------------------------

/// The first time that it prints, and when it is done. Not of what goes back.
#[tokio::test]
async fn the_requester_is_told_when_it_starts_and_when_it_is_done() {
    let mail = FakeMail::start();
    let settings = [
        &mail.settings()[..],
        &[("PUBLIC_URL", "https://rollcall.example.com")],
    ]
    .concat();
    let desk = queued_on(Server::start_with(&settings), 2).await;
    desk.sql(
        "UPDATE user SET email = username || '@example.com';
         INSERT INTO notification_choice (user_id, kind, channel, \"on\")
         SELECT id, 'new_request', 'email', 0 FROM user",
    )
    .await;
    print_job(&desk, 1, RUNNING, &[]).await;
    print_job(&desk, 2, FINISHED, &[]).await;
    print_job(&desk, 3, FAILED, &[]).await;
    let mut said = String::new();
    // The email of the approval may still be on its way.
    let approved = || {
        mail.emails()
            .iter()
            .any(|it| it.subject().contains("approved"))
    };
    wait_until("the email of the approval", approved).await;
    let mut count = mail.emails().len();
    let mut tell = async |what: &str| {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let emails = mail.emails();
        let new: Vec<String> = emails[count..].iter().map(|it| it.subject()).collect();
        count = emails.len();
        said += &format!("{what}: {new:?}\n");
    };

    done(link(&desk, 1, QUEUED, 1).await);
    tell("it prints").await;
    done(unlink(&desk, 1, PRINTING, 1).await);
    tell("it doesn't").await;
    done(link(&desk, 1, QUEUED, 1).await);
    tell("it prints again").await;
    done(unlink(&desk, 1, PRINTING, 1).await);
    done(link(&desk, 1, QUEUED, 2).await);
    done(link(&desk, 1, QUEUED, 3).await);
    done(correct(&desk, 2, FAILED).await);
    tell("one finished and one failed").await;
    done(correct(&desk, 2, FINISHED).await);
    done(correct(&desk, 3, FINISHED).await);
    tell("both finished").await;

    // Printed anew, it starts for the first time again.
    let grams = desk.grams(1, &[10]).await;
    desk.put_in(1, FAILED).await;
    desk.moved(1, FAILED, QUEUED, json!({ "grams": grams }))
        .await;
    tell("sent back").await;
    done(link(&desk, 1, QUEUED, 1).await);
    tell("it prints anew").await;
    let second = desk.submitted(json!({"title": "Second"})).await;
    desk.approved(second, &[10]).await;
    tell("another").await;
    print_job(&desk, 4, FINISHED, &[]).await;
    done(link(&desk, second, QUEUED, 4).await);
    tell("the other is done at once").await;

    assert_snapshot!(said);
}

// --- Who may -----------------------------------------------------------------------------------

/// Only people, because the history names them.
#[tokio::test]
async fn only_editors_who_signed_in_fix_print_jobs() {
    const ADMIN_TOKEN: &str = "an-admin-token";
    let desk = queued_on(Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]), 1).await;
    let server = &desk.shelf.server;
    let tokens = [
        ("a scanner", desk.shelf.scanner.clone()),
        ("an Editor's token", server.machine_token("editor").await),
        ("an Admin's token", server.machine_token("admin").await),
        ("ADMIN_TOKEN", ADMIN_TOKEN.to_owned()),
    ];
    let mut said = String::new();
    for (method, path) in [
        (Method::POST, format!("{REQUESTS}/1/print-jobs")),
        (Method::DELETE, format!("{REQUESTS}/1/print-jobs/1")),
        (Method::PUT, format!("{PRINT_JOBS}/1/result")),
        (Method::PUT, format!("{PRINT_JOBS}/1/usage/1")),
    ] {
        said += &format!("{method} {path}\n");
        let body = json!({});
        let request = server.request(method.clone(), &path).json(&body);
        said += &format!("  nobody: {}\n", short(&send(request).await));
        for (name, session) in [
            ("a Viewer", &desk.vic),
            ("the requester", &desk.rita),
            ("an Editor", &desk.editor),
            ("an Admin", &desk.admin),
        ] {
            let request = server.write(method.clone(), &path, session).json(&body);
            let answer = send(request).await;
            // They got past who may.
            let why = if answer.status == 422 {
                "422".to_owned()
            } else {
                short(&answer)
            };
            said += &format!("  {name}: {why}\n");
        }
        for (name, token) in &tokens {
            let request = server.request(method.clone(), &path).bearer_auth(token);
            said += &format!("  {name}: {}\n", short(&send(request.json(&body)).await));
        }
        let request = server.request(method, &path);
        let request = request.header("Cookie", support::callers::cookie(&desk.admin));
        let answer = send(request.json(&body)).await;
        said += &format!("  without the header: {}\n", short(&answer));
    }
    assert_snapshot!(said);
}
