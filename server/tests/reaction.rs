//! What a change of stock does to the print requests that wait for filament, as soon as it
//! changes: they take holds, and one that is covered moves to Queued.
//!
//! The requests are put in the database as they would be after Approve.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use rollcall::decoder::SyntheticTag;
use serde_json::{Value, json};
use support::shelf::{PRODUCTS, SPOOLS, Shelf, done, same_tag};

const BLACK: &str = "000000FF";

/// A print request in this status, with a filament choice for each of these: SQL for what it
/// is of (a product's ID, or a catalog color), and its grams.
struct Request {
    id: i64,
    status: &'static str,
    priority: &'static str,
    needed_by: &'static str,
    choices: Vec<(&'static str, &'static str)>,
}

fn request(id: i64, status: &'static str, grams: &'static str) -> Request {
    Request {
        id,
        status,
        priority: "normal",
        needed_by: "NULL",
        choices: vec![("1, NULL", grams)],
    }
}

/// Black, received, as product 1 and spool 1; and the user `editor` as the requester.
async fn with_requests(requests: &[Request]) -> Shelf {
    let shelf = Shelf::with_catalog().await;
    shelf.scan(&same_tag(1, BLACK), "received").await;
    add(&shelf, requests).await;
    shelf
}

async fn add(shelf: &Shelf, requests: &[Request]) {
    for request in requests {
        let Request {
            id,
            status,
            priority,
            needed_by,
            choices,
        } = request;
        let mut sql = format!(
            "INSERT INTO print_request (id, requester_id, title, notes, quantity, needed_by,
                                        priority, link, status, created_at, updated_at)
             VALUES ({id}, 1, 'Lamp', '', 1, {needed_by}, '{priority}', NULL, '{status}',
                     '2026-11-01 08:00:00.000000', '2026-11-01 08:00:00.000000');"
        );
        for (position, (of, grams)) in choices.iter().enumerate() {
            let choice = id * 10 + i64::try_from(position).unwrap();
            sql += &format!(
                "INSERT INTO filament_choice (id, request_id, position, product_id, catalog_uuid,
                                              note, grams)
                 VALUES ({choice}, {id}, {position}, {of}, '', {grams});"
            );
        }
        shelf.server.sql(&sql).await;
    }
}

async fn hold(shelf: &Shelf, choice: i64, spool: i64, grams: i64) {
    shelf
        .server
        .sql(&format!(
            "INSERT INTO spool_hold (spool_id, grams, holder_type, holder_id, created_at)
             VALUES ({spool}, {grams}, 'filament_choice', {choice}, '2026-11-01 08:00:00.000000')"
        ))
        .await;
}

/// The requests' statuses, and the holds as `choice: spool grams`.
async fn state(shelf: &Shelf) -> String {
    let requests = "SELECT coalesce(group_concat(id || ' ' || status, ', '), '')
                    FROM print_request";
    let holds = "SELECT coalesce(group_concat(holder_id || ': ' || spool_id || ' ' || grams || ' g'
                                     || coalesce(' ' || release_reason, ''), ', '), 'no holds')
                 FROM spool_hold";
    let requests = shelf.server.value(requests).await.unwrap();
    let holds = shelf.server.value(holds).await.unwrap();
    format!("{requests}; {holds}")
}

// --- What sets it off --------------------------------------------------------------------------

/// Everything that is written, and no email or notification.
#[tokio::test]
async fn a_received_spool_queues_the_request_that_waits_for_it() {
    let shelf = with_requests(&[request(1, "waiting_on_filament", "1500")]).await;
    hold(&shelf, 10, 1, 1000).await;

    shelf.scan(&same_tag(2, BLACK), "received").await;

    let tables = ["print_request", "request_history", "spool_hold"];
    assert_snapshot!(shelf.stored(&tables).await);
}

/// Each kind of change that adds stock, with a request that needs what it adds.
#[tokio::test]
async fn every_change_that_adds_stock_sets_it_off() {
    let mut said = String::new();
    let events = format!("{SPOOLS}/1/events");
    for change in [
        "opened scan",
        "spool by hand",
        "grams",
        "undo",
        "reopened",
        "link",
    ] {
        let of = if change == "link" {
            "NULL, 'jade'"
        } else {
            "1, NULL"
        };
        let mut waiting = request(1, "waiting_on_filament", "1500");
        waiting.choices[0].0 = of;
        let shelf = with_requests(&[waiting]).await;
        match change {
            "opened scan" => drop(shelf.scan(&same_tag(2, BLACK), "opened").await),
            "spool by hand" => drop(shelf.spool_added(1).await),
            "grams" => {
                let body = json!({"net_weight_g": 2000, "grams_left_g": 1500});
                let path = format!("{SPOOLS}/1");
                done(shelf.by(&shelf.admin, Method::PATCH, &path, body).await);
            }
            "undo" => {
                let empty = json!({"action": "empty"});
                let empty = done(shelf.post(&events, empty).await);
                shelf
                    .server
                    .sql("UPDATE spool SET grams_left_g = 1500")
                    .await;
                said += &format!("  empty -> {}\n", state(&shelf).await);
                done(shelf.undo(&empty["event"]["id"]).await);
            }
            "reopened" => {
                done(shelf.post(&events, json!({"action": "empty"})).await);
                shelf
                    .server
                    .sql("UPDATE spool SET grams_left_g = 1500")
                    .await;
                done(shelf.post(&events, json!({"action": "opened"})).await);
            }
            _ => {
                shelf
                    .server
                    .sql("UPDATE spool SET grams_left_g = 1500")
                    .await;
                let link = json!({"catalog_color": "jade"});
                done(shelf.patch(&format!("{PRODUCTS}/1"), link).await);
            }
        }
        said += &format!("{change} -> {}\n", state(&shelf).await);
    }
    assert_snapshot!(said);
}

/// Merging a possible duplicate gives a request for the color its spools.
#[tokio::test]
async fn a_merge_sets_it_off() {
    let shelf = Shelf::with_catalog().await;
    let hand = json!({"catalog_color": "black", "spools": 1});
    done(shelf.post("/api/v1/shopping-list/hand-reasons", hand).await);
    let mut waiting = request(1, "waiting_on_filament", "500");
    waiting.choices[0].0 = "NULL, 'black'";
    add(&shelf, &[waiting]).await;
    shelf.scan(&same_tag(1, "050505FF"), "received").await;
    assert_eq!(state(&shelf).await, "1 waiting_on_filament; no holds");

    let same = json!({"candidate_id": 1});
    let path = "/api/v1/review/duplicates/1/same-product";
    done(shelf.post(path, same).await);

    assert_snapshot!(state(&shelf).await);
}

/// These change no stock, so nothing is tried again: the request stays though it is covered.
#[tokio::test]
async fn a_change_that_is_not_of_stock_does_not_set_it_off() {
    let shelf = with_requests(&[request(1, "waiting_on_filament", "500")]).await;
    let spool = format!("{SPOOLS}/1");

    shelf.scan(&same_tag(1, BLACK), "lookup").await;
    done(
        shelf
            .patch(
                &spool,
                json!({"location": "Shelf", "notes": "x", "spool_price_minor": 5}),
            )
            .await,
    );
    done(shelf.patch(SPOOLS, json!({"spool_ids": [1]})).await);
    shelf.product_made("Other", "PLA", BLACK).await;
    done(
        shelf
            .patch(&format!("{PRODUCTS}/1"), json!({"low_stock_threshold": 2}))
            .await,
    );
    let unread = json!({"read_ok": false, "blocks": []});
    shelf
        .scan_with(&same_tag(2, BLACK), "received", unread)
        .await;
    done(
        shelf
            .post("/api/v1/review/tags/A0B1C202/dismiss", json!({}))
            .await,
    );
    assert_eq!(state(&shelf).await, "1 waiting_on_filament; no holds");

    // The same grams again are a change, as is an action that the spool is already in.
    let same = json!({"action": "received"});
    done(shelf.post(&format!("{SPOOLS}/1/events"), same).await);
    assert_eq!(state(&shelf).await, "1 queued; 10: 1 500 g");
}

// --- Which requests, and in which order --------------------------------------------------------

/// Active-tab order: the priority, then the day it is needed by, then the oldest.
#[tokio::test]
async fn new_stock_goes_to_the_requests_in_order() {
    let mut requests = Vec::new();
    for (id, priority, needed_by) in [
        (1, "no_rush", "'2026-11-02'"),
        (2, "normal", "NULL"),
        (3, "normal", "'2026-12-24'"),
        (4, "normal", "'2026-12-23'"),
        (5, "urgent", "NULL"),
        (6, "urgent", "NULL"),
    ] {
        requests.push(Request {
            priority,
            needed_by,
            ..request(id, "waiting_on_filament", "300")
        });
    }
    let shelf = with_requests(&requests).await;
    // Older than number 5.
    shelf
        .server
        .sql("UPDATE print_request SET created_at = '2026-10-01 08:00:00.000000' WHERE id = 6")
        .await;

    shelf.scan(&same_tag(1, BLACK), "opened").await;
    let first = state(&shelf).await;
    shelf.scan(&same_tag(2, BLACK), "received").await;

    assert_snapshot!(format!("{first}\n{}", state(&shelf).await));
}

/// Open spools first, the emptiest first, and then the sealed ones.
#[tokio::test]
async fn holds_use_up_what_is_open_first() {
    let shelf = with_requests(&[]).await;
    for number in 2..8 {
        shelf.scan(&same_tag(number, BLACK), "received").await;
    }
    shelf
        .server
        .sql(
            "UPDATE spool SET grams_left_g = 100 * id;
             UPDATE spool SET state = 'open' WHERE id IN (4, 5, 6);
             UPDATE spool SET grams_left_g = NULL WHERE id = 6;
             UPDATE spool SET grams_left_g = 0 WHERE id = 7;
             UPDATE spool SET state = 'empty' WHERE id = 1",
        )
        .await;
    hold(&shelf, 99, 5, 450).await;
    add(&shelf, &[request(1, "approved", "800")]).await;

    done(
        shelf
            .patch(&format!("{PRODUCTS}/1"), json!({"catalog_color": "red"}))
            .await,
    );

    assert_snapshot!(state(&shelf).await);
}

#[tokio::test]
async fn only_requests_that_wait_with_grams_are_tried() {
    let statuses = [
        "submitted",
        "approved",
        "waiting_on_filament",
        "queued",
        "printing",
        "done",
        "failed",
        "rejected",
        "cancelled",
    ];
    let mut requests: Vec<Request> = Vec::new();
    for (id, status) in (1..).zip(statuses) {
        requests.push(request(id, status, "10"));
    }
    // Approved before grams were asked, of one choice or both; and one without choices.
    requests.push(request(10, "approved", "NULL"));
    let mut partly = request(11, "waiting_on_filament", "10");
    partly.choices.push(("1, NULL", "NULL"));
    requests.push(partly);
    let mut empty = request(12, "waiting_on_filament", "10");
    empty.choices.clear();
    requests.push(empty);
    let shelf = with_requests(&requests).await;

    shelf.scan(&same_tag(1, BLACK), "opened").await;

    assert_snapshot!(state(&shelf).await);
}

/// What it can't have in full, it keeps in part, and waits.
#[tokio::test]
async fn a_request_with_several_filaments_waits_for_all_of_them() {
    let mut both = request(1, "waiting_on_filament", "600");
    both.choices.push(("1, NULL", "600"));
    both.choices.push(("NULL, 'jade'", "100"));
    let shelf = with_requests(&[both]).await;
    let mut said = String::new();

    shelf.scan(&same_tag(2, BLACK), "received").await;
    said += &format!("{}\n", state(&shelf).await);
    let jade = SyntheticTag {
        variant_id: "A00-W1".to_owned(),
        ..same_tag(3, "FFFFFFFF")
    };
    shelf.scan(&jade, "opened").await;
    said += &format!("{}\n", state(&shelf).await);

    assert_snapshot!(said);
}

// --- Spools that go ----------------------------------------------------------------------------

#[tokio::test]
async fn a_spool_that_is_gone_lets_go_of_its_holds() {
    let mut said = String::new();
    for spare in [false, true] {
        let shelf = with_requests(&[request(1, "queued", "400")]).await;
        hold(&shelf, 10, 1, 400).await;
        if spare {
            shelf.scan(&same_tag(2, BLACK), "received").await;
        }

        let empty = shelf.scan(&same_tag(1, BLACK), "empty").await;
        said += &format!("empty -> {}\n", state(&shelf).await);
        shelf.undo(&empty["event_id"]).await;
        said += &format!("undone -> {}\n", state(&shelf).await);
    }
    assert_snapshot!(said);
}

/// The spool isn't known any more, which is also gone.
#[tokio::test]
async fn undoing_a_received_lets_go_of_its_holds() {
    let shelf = with_requests(&[request(1, "queued", "400")]).await;
    hold(&shelf, 10, 1, 400).await;
    let event = shelf.server.value("SELECT id FROM event").await.unwrap();

    done(shelf.undo(&json!(event)).await);

    assert_snapshot!(shelf.stored(&["spool_hold"]).await);
    assert_snapshot!(state(&shelf).await);
}

/// SQL for a finished print job of a request, which was its attempt with this number.
fn printed(job: i64, request: i64, attempt: i64) -> String {
    format!(
        "INSERT INTO print_job (id, printer_name, task_id, started_at, result)
         VALUES ({job}, 'P1S', 't{job}', '2026-11-01 08:00:00.000000', 'finished');
         INSERT INTO request_print_job (id, print_job_id, request_id, attempt)
         VALUES ({job}, {job}, {request}, {attempt})"
    )
}

/// Between two print jobs a queued request goes back to waiting when its filament goes. What
/// its finished jobs took counts as had.
#[tokio::test]
async fn a_request_between_its_print_jobs_can_go_back_to_waiting() {
    let mut said = String::new();
    // The attempt that the job was, and how often the request failed before.
    for (what, attempt, failed) in [
        ("this attempt", 1, 0),
        ("an attempt before", 1, 1),
        ("this attempt, the third", 3, 2),
    ] {
        let shelf = with_requests(&[request(1, "queued", "900")]).await;
        hold(&shelf, 10, 1, 600).await;
        shelf.server.sql(&printed(1, 1, attempt)).await;
        let taken = "INSERT INTO taken_share (request_print_job_id, hold_id, grams)
                     VALUES (1, 1, 300)";
        shelf.server.sql(taken).await;
        for number in 0..failed {
            let to = if number == 0 {
                "queued"
            } else {
                "waiting_on_filament"
            };
            shelf
                .server
                .sql(&format!(
                    "INSERT INTO request_history (request_id, kind, at, from_value, to_value)
                     VALUES (1, 'status_changed', '2026-11-01 08:00:00.000000', 'failed', '{to}')"
                ))
                .await;
        }

        shelf.scan(&same_tag(1, BLACK), "opened").await;
        said += &format!("{what}: {}\n", state(&shelf).await);
        shelf.scan(&same_tag(1, BLACK), "empty").await;
        said += &format!("  empty: {}\n", state(&shelf).await);
        shelf.scan(&same_tag(2, BLACK), "received").await;
        said += &format!("  received: {}\n", state(&shelf).await);
    }
    assert_snapshot!(said);
}

/// More is held than is left: the first in order has it, and the later is short.
#[tokio::test]
async fn an_over_held_spool_s_grams_go_to_the_first_in_order() {
    let first = Request {
        priority: "urgent",
        ..request(2, "waiting_on_filament", "300")
    };
    let requests = [request(1, "waiting_on_filament", "400"), first];
    let shelf = with_requests(&requests).await;
    hold(&shelf, 10, 1, 400).await;
    hold(&shelf, 20, 1, 300).await;

    let body = json!({"grams_left_g": 500});
    let path = format!("{SPOOLS}/1");
    done(shelf.by(&shelf.admin, Method::PATCH, &path, body).await);

    assert_snapshot!(state(&shelf).await);
}

/// Each spool is shared on its own: the first in order is covered by both of its spools, and the
/// later has only what the first left.
#[tokio::test]
async fn each_over_held_spool_is_shared_on_its_own() {
    let requests = [
        request(1, "waiting_on_filament", "700"),
        request(2, "waiting_on_filament", "600"),
    ];
    let shelf = with_requests(&[]).await;
    shelf.spool_added(1).await;
    shelf
        .server
        .sql("UPDATE spool SET grams_left_g = 500 WHERE id = 2")
        .await;
    add(&shelf, &requests).await;
    for (choice, spool, grams) in [(10, 1, 500), (10, 2, 200), (20, 1, 300), (20, 2, 300)] {
        hold(&shelf, choice, spool, grams).await;
    }

    let body = json!({"grams_left_g": 600});
    let path = format!("{SPOOLS}/1");
    done(shelf.by(&shelf.admin, Method::PATCH, &path, body).await);

    assert!(
        state(&shelf)
            .await
            .starts_with("1 queued, 2 waiting_on_filament;"),
        "{}",
        state(&shelf).await
    );
}

/// The answer to a scan doesn't say it, and is the same when it is sent again.
#[tokio::test]
async fn a_scan_sent_again_does_not_set_it_off_again() {
    let shelf = with_requests(&[request(1, "waiting_on_filament", "1500")]).await;
    let body = support::shelf::scan_body(&same_tag(2, BLACK), "received", json!({}));
    let first = shelf.post_scan(&shelf.scanner, &body).await;
    let queued = shelf.stored(&["request_history", "spool_hold"]).await;
    add(&shelf, &[request(2, "waiting_on_filament", "100")]).await;

    let again = shelf.post_scan(&shelf.scanner, &body).await;

    assert_eq!(again.text, first.text);
    assert_eq!(
        shelf.stored(&["request_history", "spool_hold"]).await,
        queued
    );
    let status: Value = json!(
        shelf
            .server
            .value("SELECT status FROM print_request WHERE id = 2")
            .await
    );
    assert_eq!(status, "waiting_on_filament");
}
