//! `GET /api/v1/requests/{id}`: what a request shows, which depends on who asks. What each caller
//! may do to it is in request_access.rs.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::requests::{APPROVED, Desk, SUBMITTED, WAITING};
use support::server::Server;
use support::shelf::told;

const ADMIN_TOKEN: &str = "an-admin-token";

/// What differs on every run.
const TIMES: [&str; 3] = ["created_at", "updated_at", "at"];

async fn as_told(desk: &Desk, session: &str, id: i64) -> Value {
    let answer = desk.get(session, &format!("/{id}")).await;
    assert_eq!(answer.status, 200, "{}", answer.text);
    answer.json_without(&TIMES)
}

// --- Filaments ---------------------------------------------------------------------------------

/// A product, and a catalog color in each of its forms: linked to a product, of several colors,
/// merged into another, and gone from the catalog.
#[tokio::test]
async fn each_kind_of_filament_is_shown() {
    let desk = Desk::new().await;
    let id = desk
        .submitted(json!({"choices": [
            {"product_id": 2, "note": "for the foot"}, {"catalog_color": "black"},
            {"catalog_color": "whisper"}, {"catalog_color": "red"}, {"catalog_color": "jade"},
            {"catalog_color": "cream"},
        ]}))
        .await;
    desk.sql(
        r#"DELETE FROM catalog_size WHERE variant_uuid IN ('jade', 'cream');
           DELETE FROM catalog_variant WHERE uuid IN ('jade', 'cream');
           UPDATE catalog_variant SET moved_from = '["jade"]' WHERE uuid = 'red';
           UPDATE filament_choice SET catalog_hexes = '["F3E0B8", "000000"]'
           WHERE catalog_uuid = 'cream'"#,
    )
    .await;

    let seen = as_told(&desk, &desk.rita, id).await;

    assert_json_snapshot!(seen);
}

/// Only Editors and Admins see grams and holds. An Admin is told what to approve.
#[tokio::test]
async fn grams_are_for_editors() {
    let desk = Desk::on(Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)])).await;
    let id = desk
        .submitted(json!({
            "quantity": 3, "choices": [
                {"product_id": 1}, {"product_id": 2}, {"product_id": 4},
                {"catalog_color": "black"}, {"catalog_color": "jade"},
            ],
        }))
        .await;
    desk.sql(
        r#"UPDATE print_request SET model_details = '{"slicer": null, "sliced": true,
               "plates": [], "parts": [], "warnings": [], "parser_version": 1,
               "model_filaments": [{"number": 1, "type": "PLA", "color": null, "grams": 40},
                                   {"number": 2, "type": "PLA", "color": null, "grams": null}]}';
           UPDATE filament_choice SET model_filament = position + 1 WHERE position < 2"#,
    )
    .await;
    let token = desk.shelf.server.machine_token("editor").await;
    let mut said = String::new();
    let mut all = async |when: &str| {
        for (name, session) in [
            ("rita", &desk.rita),
            ("editor", &desk.editor),
            ("admin", &desk.admin),
        ] {
            let seen = desk.seen(session, id).await;
            said += &format!("{when} {name}\n");
            for choice in seen["choices"].as_array().unwrap() {
                said += &format!("  {}\n", grams_of(choice));
            }
        }
        for (name, token) in [("a token", token.as_str()), ("ADMIN_TOKEN", ADMIN_TOKEN)] {
            let seen = desk
                .ask_with_token(token, Method::GET, &format!("/{id}"), &json!({}))
                .await;
            said += &format!(
                "{when} {name}\n  {}\n",
                grams_of(&seen.json()["choices"][0])
            );
        }
    };

    all(SUBMITTED).await;
    // Black has 1300 g, and Almost black 500 g.
    desk.approved(id, &[600, 50, 100, 900, 5]).await;
    all(WAITING).await;
    for status in [APPROVED, "queued", "printing"] {
        desk.put_in(id, status).await;
        all(status).await;
    }

    assert_snapshot!(said);
}

fn grams_of(choice: &Value) -> String {
    const NAMES: [&str; 7] = [
        "suggested_grams",
        "held",
        "grams",
        "short_g",
        "available_g",
        "holds",
        "shopping",
    ];
    let shown = NAMES.iter().filter_map(|name| {
        let value = choice.get(name)?;
        Some(format!("{name} {value}"))
    });
    shown.collect::<Vec<_>>().join(", ")
}

/// How far the filament that a request is short of has come on the shopping list.
#[tokio::test]
async fn a_missing_filament_says_where_it_is_on_the_shopping_list() {
    let desk = Desk::new().await;
    let id = desk
        .submitted(json!({"choices": [{"product_id": 1}]}))
        .await;
    let stage = async || desk.seen(&desk.rita, id).await["choices"][0]["shopping"].to_string();
    // 1700 g more than there is: two spools.
    desk.approved(id, &[3000]).await;
    let mut said = format!("on the list: {}\n", stage().await);
    desk.sql("INSERT INTO shopping_list_item (product_id, on_order) VALUES (1, 1)")
        .await;
    said += &format!("one ordered: {}\n", stage().await);
    desk.sql("UPDATE shopping_list_item SET on_order = 2").await;
    said += &format!("both ordered: {}\n", stage().await);
    desk.sql("UPDATE shopping_list_item SET on_order = 0, dismissed_need = 2")
        .await;
    said += &format!("dismissed: {}\n", stage().await);
    desk.sql("UPDATE shopping_list_item SET dismissed_need = 1")
        .await;
    said += &format!("dismissed when less was needed: {}\n", stage().await);
    desk.sql("UPDATE spool SET grams_left_g = 5000, net_weight_g = 5000 WHERE id = 2")
        .await;
    said += &format!("still not held: {}\n", stage().await);
    desk.put_in(id, "printing").await;
    said += &format!("printing: {}\n", stage().await);
    assert_snapshot!(said);
    // Reading changes nothing, not even a dismissal that is over.
    let dismissed = "SELECT dismissed_need FROM shopping_list_item";
    assert_eq!(desk.shelf.server.count(dismissed).await, 1);
}

// --- The model ---------------------------------------------------------------------------------

/// What was read from the model file, with the filaments in stock that look like its own.
#[tokio::test]
async fn the_model_s_details_come_with_similar_filaments() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.sql(format!(
        r#"UPDATE print_request SET file_stored_name = 'gone.3mf', file_name = 'Lamp.3mf',
               file_size = 1234, file_sha256 = 'x', file_kind = '3mf', model_details = '{{
                   "slicer": {{"name": "OrcaSlicer", "version": null}}, "sliced": true,
                   "plates": [{{"number": 1, "seconds": 3600, "grams": 30, "objects": ["Shade"]}},
                              {{"number": 2, "seconds": null, "grams": null, "objects": []}}],
                   "model_filaments": [
                       {{"number": 1, "type": "PLA", "color": "010101", "grams": 20}},
                       {{"number": 2, "type": "petg", "color": "010101", "grams": 1}},
                       {{"number": 3, "type": null, "color": "C12E1F", "grams": null}},
                       {{"number": 4, "type": "PLA", "color": null, "grams": null}},
                       {{"number": 5, "type": "PLA", "color": "00FF00", "grams": 3}}],
                   "parts": [{{"name": "Shade", "plate": 1, "model_filament": 1}}],
                   "warnings": ["Couldn''t read the parts list."], "parser_version": 1}}'
           WHERE id = {id}"#
    ))
    .await;

    let seen = as_told(&desk, &desk.rita, id).await;

    assert_json_snapshot!([&seen["file"], &seen["model_details"]]);
}

// --- History -----------------------------------------------------------------------------------

/// Who did what, newest first. A token that was revoked keeps its name.
#[tokio::test]
async fn the_history_names_who_did_what() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let editor = desk.shelf.server.machine_token("editor").await;
    desk.sql(format!(
        "INSERT INTO machine_token (id, name, role, token_hash, created_at, revoked_at) VALUES
             (90, 'Old script', 'admin', 'x', '2026-01-01 08:00:00.000000',
              '2026-02-01 08:00:00.000000');
         INSERT INTO collection (id, name, description, owner_id, created_at) VALUES
             (1, 'House', '', 3, '2026-11-01 08:00:00.000000');
         UPDATE print_request SET collection_id = 1;
         INSERT INTO request_history
             (request_id, kind, user_id, machine_token_id, at, from_value, to_value, note,
              automatic, printer_name, from_collection, to_collection)
         VALUES
             ({id}, 'status_changed', 2, NULL, '2026-11-01 08:00:00.000000', 'submitted',
              'approved', 'Nice', 0, NULL, NULL, NULL),
             ({id}, 'priority_changed', NULL, 90, '2026-11-01 08:00:00.123400', 'normal',
              'urgent', NULL, 0, NULL, NULL, NULL),
             ({id}, 'priority_changed', NULL, NULL, '2026-11-01 08:00:00.000000', 'urgent',
              'normal', NULL, 0, NULL, NULL, NULL),
             ({id}, 'status_changed', NULL, NULL, '2026-11-01 08:00:00.000000', 'queued',
              'printing', NULL, 1, 'P1S', NULL, NULL),
             ({id}, 'photo_added', 1, NULL, '2026-11-01 08:00:00.000000', NULL, NULL, 'lamp.jpg',
              0, NULL, NULL, NULL),
             ({id}, 'collection_moved', 3, NULL, '2026-11-01 08:00:00.000000', NULL, NULL, NULL,
              0, NULL, 'Garden', 'House')"
    ))
    .await;
    let mut said = String::new();

    said += &told("rita", &desk.get(&desk.rita, "/1").await);
    // To a token, a collection has no name.
    let by_token = desk
        .ask_with_token(&editor, Method::GET, "/1", &json!({}))
        .await;
    said += &told("a token", &by_token);

    assert_snapshot!(said);
}

/// Only someone who may open the collection gets a link to it.
#[tokio::test]
async fn a_collection_of_somebody_else_can_t_be_opened() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.sql(
        "INSERT INTO collection (id, name, description, owner_id, created_at) VALUES
             (1, 'House', '', 1, '2026-11-01 08:00:00.000000');
         UPDATE print_request SET collection_id = 1",
    )
    .await;
    let shown = async |session| {
        let seen = desk.seen(session, id).await;
        json!([seen["collection"], seen["can_change_collection"]]).to_string()
    };

    assert_eq!(
        shown(&desk.rita).await,
        r#"[{"id":1,"name":"House","can_open":false},true]"#
    );
    assert_eq!(
        shown(&desk.editor).await,
        r#"[{"id":1,"name":"House","can_open":true},true]"#
    );
}

/// The oldest first.
#[tokio::test]
async fn the_photos_are_in_the_order_they_were_uploaded() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.sql(format!(
        "INSERT INTO request_photo (id, request_id, stored_name, email_stored_name, uploaded_by,
                                    uploaded_at, file_name) VALUES
             ('22222222222242228222222222222222', {id}, 'a', 'b', 2, '2026-11-03 08:00:00.000000',
              'late.jpg'),
             ('11111111111141118111111111111111', {id}, 'c', 'd', 2, '2026-11-02 08:00:00.500000',
              'early.png')"
    ))
    .await;

    let seen = desk.seen(&desk.rita, id).await;

    assert_json_snapshot!(seen["photos"]);
}

// --- Print jobs --------------------------------------------------------------------------------

/// A print job of the request, and the slots it used.
async fn job(desk: &Desk, id: i64, attempt: i64, ended: &str, result: &str, slots: &[&str]) {
    desk.sql(format!(
        "INSERT INTO print_job (id, printer_name, task_id, name, started_at, ended_at, result,
                                result_corrected)
         VALUES ({id}, 'P1S', 't{id}', 'Plate {id}', '2026-11-05 08:00:00.000000', {ended},
                 {result}, {id} = 2);
         INSERT INTO request_print_job (print_job_id, request_id, attempt)
         VALUES ({id}, 1, {attempt})"
    ))
    .await;
    for (tray, slot) in slots.iter().enumerate() {
        desk.sql(format!(
            "INSERT INTO print_job_slot
                 (print_job_id, ams_index, tray_index, spool_id, start_pct, ams_g, estimate_g,
                  admin_g, admin_by_id, admin_at)
             VALUES ({id}, 0, {tray}, {slot})"
        ))
        .await;
    }
}

const ENDED: &str = "'2026-11-05 10:00:00.000000'";

/// Each attempt's jobs, with what each used and what that cost. Only Editors see the spools.
#[tokio::test]
async fn the_print_jobs_are_shown_attempt_by_attempt() {
    let desk = Desk::new().await;
    desk.submitted(json!({})).await;
    desk.put_in(1, "printing").await;
    desk.sql(
        "UPDATE print_request SET job_count = 3;
         INSERT INTO request_history (request_id, kind, at, from_value, to_value)
         VALUES (1, 'status_changed', '2026-11-04 08:00:00.000000', 'failed', 'queued')",
    )
    .await;
    // Black costs 2 a gram; nobody knows what Shop red costs.
    let one = [
        "1, 90, -3, NULL, NULL, NULL, NULL",
        "3, NULL, NULL, 25, NULL, NULL, NULL",
    ];
    job(&desk, 1, 1, ENDED, "'failed'", &one).await;
    let two = [
        "2, 100, 15, 12, 7, 2, '2026-11-06 08:00:00.000000'",
        "1, 90, 15, NULL, NULL, NULL, NULL",
        "NULL, 90, 15, 12, NULL, NULL, NULL",
        "3, NULL, NULL, NULL, NULL, NULL, NULL",
    ];
    job(&desk, 2, 2, ENDED, "'finished'", &two).await;
    // It is still going, so it costs nothing yet.
    let three = ["2, 100, 50, NULL, NULL, NULL, NULL"];
    job(&desk, 3, 2, "NULL", "NULL", &three).await;
    // Nobody knows which spool it was.
    job(
        &desk,
        4,
        2,
        ENDED,
        "'end_not_seen'",
        &["NULL, NULL, 5, NULL, NULL, NULL, NULL"],
    )
    .await;

    let jobs = async |session| {
        let seen = as_told(&desk, session, 1).await;
        json!([
            seen["attempt"],
            seen["job_count"],
            seen["progress"],
            seen["filament_cost"],
            seen["print_jobs"],
        ])
    };

    assert_json_snapshot!([jobs(&desk.editor).await, jobs(&desk.rita).await]);
}

/// Until a print job has ended there is no cost, and that isn't the same as nothing.
#[tokio::test]
async fn a_cost_needs_a_print_job_that_ended() {
    let desk = Desk::new().await;
    desk.submitted(json!({})).await;
    desk.put_in(1, "printing").await;
    let cost = async || desk.seen(&desk.rita, 1).await["filament_cost"].to_string();

    job(&desk, 1, 1, "NULL", "NULL", &[]).await;
    let running = cost().await;
    job(&desk, 2, 1, ENDED, "'finished'", &[]).await;
    let ended = cost().await;

    assert_eq!(running, "null");
    let nothing = r#"{"known_minor":0,"unpriced_grams":0,"provisional":false}"#;
    assert_eq!(ended, nothing);
}

/// Once a spool is empty, the jobs that used it share what it held (ADR-0029), also those of
/// other requests.
#[tokio::test]
async fn the_jobs_of_an_empty_spool_share_what_it_held() {
    let desk = Desk::new().await;
    desk.submitted(json!({})).await;
    desk.put_in(1, "done").await;
    desk.sql(
        "UPDATE spool SET state = 'empty', emptied_at = '2026-11-06 08:00:00.000000',
             grams_left_g = 0 WHERE id = 1;
         INSERT INTO print_job (id, printer_name, task_id, started_at, ended_at, result)
         VALUES (9, 'X1', 't9', '2026-11-02 08:00:00.000000', '2026-11-02 09:00:00.000000',
                 'finished');
         INSERT INTO print_job_slot (print_job_id, ams_index, tray_index, spool_id, start_pct,
                                     ams_g)
         VALUES (9, 0, 0, 1, 60, 200)",
    )
    .await;
    job(
        &desk,
        1,
        1,
        ENDED,
        "'finished'",
        &["1, 40, 100, NULL, NULL, NULL, NULL"],
    )
    .await;
    job(
        &desk,
        2,
        1,
        ENDED,
        "'finished'",
        &["1, 30, 7, 9, 60, 2, '2026-11-06 08:00:00.000000'"],
    )
    .await;

    let seen = as_told(&desk, &desk.editor, 1).await;

    assert_json_snapshot!([&seen["filament_cost"], &seen["print_jobs"]]);
}
