//! `GET /api/v1/requests`: which requests are listed, in what order, and what a row shows. And
//! how many are Submitted.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::Answer;
use support::requests::Desk;
use support::shelf::{done, told};

/// A request as SQL, asked for on a day of November 2026.
struct Row {
    id: i64,
    /// 3 is rita, 4 is sam and 1 is `editor`.
    requester: i64,
    status: &'static str,
    priority: &'static str,
    needed_by: &'static str,
    day: i64,
}

const fn row(id: i64, requester: i64, status: &'static str, day: i64) -> Row {
    Row {
        id,
        requester,
        status,
        priority: "normal",
        needed_by: "NULL",
        day,
    }
}

async fn add(desk: &Desk, rows: &[Row]) {
    for Row {
        id,
        requester,
        status,
        priority,
        needed_by,
        day,
    } in rows
    {
        desk.sql(format!(
            "INSERT INTO print_request (id, requester_id, title, notes, quantity, needed_by,
                                        priority, status, created_at, updated_at)
             VALUES ({id}, {requester}, 'Request {id}', 'x', 1, {needed_by}, '{priority}',
                     '{status}', '2026-11-{day:02} 08:00:00.000000',
                     '2026-11-{day:02} 08:00:00.000000')"
        ))
        .await;
    }
}

/// A move in a request's history, on a day of November.
async fn moved(desk: &Desk, request: i64, to: &str, day: i64) {
    desk.sql(format!(
        "INSERT INTO request_history (request_id, kind, at, from_value, to_value)
         VALUES ({request}, 'status_changed', '2026-11-{day:02} 09:00:00.000000', 'x', '{to}')"
    ))
    .await;
}

fn ids(answer: Answer) -> Vec<i64> {
    let rows = done(answer);
    let rows = rows.as_array().unwrap();
    rows.iter().map(|row| row["id"].as_i64().unwrap()).collect()
}

/// The most urgent first, then the ones needed first, then the oldest.
#[tokio::test]
async fn the_active_tab_is_in_the_order_of_urgency() {
    let desk = Desk::new().await;
    let row = |id, day, priority, needed_by| Row {
        priority,
        needed_by,
        ..row(id, 3, "submitted", day)
    };
    add(
        &desk,
        &[
            row(1, 1, "no_rush", "'2026-12-01'"),
            row(2, 9, "normal", "NULL"),
            row(3, 8, "normal", "NULL"),
            row(4, 7, "normal", "'2026-12-09'"),
            row(5, 9, "normal", "'2026-12-01'"),
            row(6, 9, "urgent", "NULL"),
            row(7, 8, "normal", "NULL"),
        ],
    )
    .await;

    let listed = ids(desk.get(&desk.admin, "").await);

    assert_eq!(listed, [6, 5, 4, 3, 7, 2, 1]);
}

/// The last one closed first. One without a move counts from when it was last changed.
#[tokio::test]
async fn the_closed_tab_is_in_the_order_of_the_last_moves() {
    let desk = Desk::new().await;
    add(
        &desk,
        &[
            row(1, 3, "picked_up", 1),
            row(2, 3, "rejected", 1),
            row(3, 3, "cancelled", 20),
            row(4, 3, "cancelled", 1),
            row(5, 3, "failed", 1),
            row(6, 3, "rejected", 1),
        ],
    )
    .await;
    for (request, day) in [(1, 3), (1, 25), (2, 10), (4, 22), (6, 10)] {
        moved(&desk, request, "done", day).await;
    }

    let closed = ids(desk.get(&desk.admin, "?tab=closed").await);
    let active = ids(desk.get(&desk.admin, "?tab=active").await);

    assert_eq!(closed, [1, 4, 3, 6, 2]);
    assert_eq!(active, [5]);
}

#[tokio::test]
async fn the_list_can_be_filtered() {
    let desk = Desk::new().await;
    add(
        &desk,
        &[
            row(1, 3, "submitted", 1),
            row(2, 4, "queued", 2),
            row(3, 1, "failed", 3),
            row(4, 3, "queued", 4),
            row(5, 1, "picked_up", 5),
            row(6, 3, "rejected", 6),
        ],
    )
    .await;
    desk.sql(
        "INSERT INTO collection (id, name, description, owner_id, created_at) VALUES
             (1, 'House', '', 3, '2026-11-01 08:00:00.000000'),
             (2, 'Nobody''s', '', NULL, '2026-11-01 08:00:00.000000');
         UPDATE print_request SET collection_id = 1 WHERE id IN (1, 2, 6);
         UPDATE print_request SET collection_id = 2 WHERE id = 3",
    )
    .await;
    let mut said = String::new();
    for query in [
        "",
        "?mine=true",
        "?mine=0",
        "?status=queued",
        "?status=queued&status=failed",
        "?status=queued&mine=yes",
        "?tab=closed&status=queued",
        "?tab=closed",
        "?tab=closed&mine=1",
        "?collection=1",
        "?collection=1&tab=closed",
        "?collection=2",
        "?collection=9",
        "?status=picked_up",
        "?status=queued&status=rejected&collection=9",
        "?tab=both&status=x&status=queued&status=&mine=perhaps&collection=x",
        "?mine=",
        "?tab=",
        "?collection=",
    ] {
        said += &format!("{query}\n");
        for (name, session) in [
            ("editor", &desk.editor),
            ("rita", &desk.rita),
            ("sam", &desk.sam),
        ] {
            let answer = desk.get(session, query).await;
            let listed = if answer.status == 200 {
                format!("{:?}", ids(answer))
            } else {
                format!("{} {}", answer.status, answer.text)
            };
            said += &format!("  {name}: {listed}\n");
        }
    }
    let token = desk.shelf.server.machine_token("editor").await;
    for query in ["", "?mine=true", "?collection=1"] {
        let answer = desk
            .ask_with_token(&token, Method::GET, query, &json!({}))
            .await;
        said += &told(format!("a token{query}"), &answer);
    }
    assert_snapshot!(said);
}

/// Every form of each field.
#[tokio::test]
async fn a_row_shows_the_request() {
    let desk = Desk::new().await;
    desk.submitted(json!({
        "title": "Whole", "quantity": 2, "needed_by": "2199-01-05", "priority": "urgent",
        "link": "https://example.com",
        "choices": [
            {"product_id": 2}, {"catalog_color": "whisper"}, {"catalog_color": "cream"},
        ],
    }))
    .await;
    for (title, file, link) in [
        ("A file", "'a.stl'", "NULL"),
        ("Both", "'b.stl'", "'https://example.com'"),
        ("Only notes", "NULL", "NULL"),
    ] {
        let id = desk.submitted(json!({ "title": title })).await;
        desk.sql(format!(
            "UPDATE print_request SET file_stored_name = {file}, file_name = 'x.stl',
                 file_size = 3, file_sha256 = 'x', file_kind = 'stl', link = {link}
             WHERE id = {id}"
        ))
        .await;
    }
    // The first color leaves the catalog, and keeps the name it had.
    desk.sql(
        "DELETE FROM catalog_size WHERE variant_uuid = 'cream';
         DELETE FROM catalog_variant WHERE uuid = 'cream';
         UPDATE catalog_variant SET name = 'New whisper' WHERE uuid = 'whisper'",
    )
    .await;

    let rows = desk.get(&desk.rita, "").await;

    assert_json_snapshot!(rows.json_without(&["created_at"]));
}

/// Only the print jobs of this attempt count.
#[tokio::test]
async fn a_row_shows_how_far_the_print_jobs_are() {
    let desk = Desk::new().await;
    add(
        &desk,
        &[
            row(1, 3, "printing", 1),
            row(2, 3, "queued", 2),
            row(3, 3, "queued", 3),
        ],
    )
    .await;
    desk.sql(
        "UPDATE print_request SET job_count = 5;
         INSERT INTO request_history (request_id, kind, at, from_value, to_value) VALUES
             (1, 'status_changed', '2026-11-03 08:00:00.000000', 'failed', 'queued'),
             (3, 'status_changed', '2026-11-03 08:00:00.000000', 'failed', 'waiting_on_filament')",
    )
    .await;
    for (job, request, attempt, result) in [
        (1, 1, 1, "'finished'"),
        (2, 1, 2, "'finished'"),
        (3, 1, 2, "'failed'"),
        (4, 1, 2, "NULL"),
        (5, 1, 2, "'finished'"),
        (6, 3, 1, "'finished'"),
    ] {
        desk.sql(format!(
            "INSERT INTO print_job (id, printer_name, task_id, started_at, result)
             VALUES ({job}, 'P1S', 't{job}', '2026-11-05 08:00:00.000000', {result});
             INSERT INTO request_print_job (print_job_id, request_id, attempt)
             VALUES ({job}, {request}, {attempt})"
        ))
        .await;
    }

    let rows = desk.get(&desk.rita, "").await.json();
    let progress: Vec<&Value> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["progress"])
        .collect();

    assert_json_snapshot!(progress);
}

/// Every Submitted request counts, whoever asks.
#[tokio::test]
async fn the_submitted_requests_are_counted() {
    let desk = Desk::new().await;
    let count = async || desk.get(&desk.editor, "/count").await.text;
    assert_eq!(count().await, r#"{"submitted":0}"#);
    add(
        &desk,
        &[
            row(1, 3, "submitted", 1),
            row(2, 4, "submitted", 2),
            row(3, 1, "approved", 3),
        ],
    )
    .await;

    assert_eq!(count().await, r#"{"submitted":2}"#);
}
