//! Submitting a print request and editing it: what is stored, and what is refused.

mod support;

use std::fs;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::requests::{Desk, request, with};
use support::server::Server;
use support::shelf::{done, told};

/// Far enough away.
const LATER: &str = "2199-01-05";

const DETAILS: &str = r##"{"slicer": {"name": "BambuStudio", "version": "2.1"}, "sliced": true,
    "plates": [{"number": 1, "seconds": 3600, "grams": 30, "objects": ["Shade", "Foot"]}],
    "model_filaments": [
        {"number": 1, "type": "PLA", "color": "010101", "grams": 20},
        {"number": 3, "type": null, "color": null, "grams": 10}],
    "parts": [{"name": "Shade", "plate": 1, "model_filament": 1}],
    "warnings": ["Couldn't read the parts list."], "parser_version": 1}"##;

const UPLOAD: &str = "11111111-1111-4111-8111-111111111111";
const OTHER_UPLOAD: &str = "22222222-2222-4222-8222-222222222222";

/// A model file that a user has uploaded, as the upload route leaves it.
async fn uploaded(desk: &Desk, id: &str, user: i64, kind: &str, details: &str) {
    let (id, stored) = (id.replace('-', ""), format!("stored-{}.{kind}", &id[..8]));
    let details = details.replace('\'', "''");
    let details = if details.is_empty() {
        "NULL".to_owned()
    } else {
        format!("'{details}'")
    };
    desk.sql(format!(
        "INSERT INTO request_upload (id, user_id, stored_name, file_name, size, sha256, kind,
                                     model_details, created_at)
         VALUES ('{id}', {user}, '{stored}', 'Lamp.{kind}', 12, 'a hash', '{kind}', {details},
                 '2026-11-01 08:00:00.000000')"
    ))
    .await;
    fs::create_dir_all(files(desk)).unwrap();
    fs::write(files(desk).join(stored), "a model").unwrap();
}

fn files(desk: &Desk) -> std::path::PathBuf {
    desk.shelf
        .server
        .program
        .folder
        .path()
        .join("request-files")
}

/// The names of the files on disk.
fn kept(desk: &Desk) -> Vec<String> {
    let names = fs::read_dir(files(desk)).unwrap();
    let mut names: Vec<String> = names
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

async fn collections(desk: &Desk) {
    desk.sql(
        "INSERT INTO collection (id, name, description, owner_id, created_at) VALUES
             (1, 'Rita''s house', '', 3, '2026-11-01 08:00:00.000000'),
             (2, 'Rita''s garden', '', 3, '2026-11-01 08:00:00.000000'),
             (3, 'Sam''s', '', 4, '2026-11-01 08:00:00.000000')",
    )
    .await;
}

// --- Submitting --------------------------------------------------------------------------------

#[tokio::test]
async fn a_small_request_has_the_usual_values() {
    let desk = Desk::new().await;

    let said = desk.submitting(request(json!({}))).await;

    assert_snapshot!(said + &desk.stored().await);
}

/// Every field, with spaces around the texts, and one filament of each kind.
#[tokio::test]
async fn a_full_request_is_stored_whole() {
    let desk = Desk::new().await;
    uploaded(&desk, UPLOAD, 3, "3mf", DETAILS).await;
    collections(&desk).await;

    let answer = desk
        .ask(
            &desk.rita,
            Method::POST,
            "",
            &json!({
                "title": "  Lamp \u{1f}", "notes": " For the hall. ", "quantity": 3,
                "needed_by": LATER, "priority": "urgent", "link": " https://example.com/lamp ",
                "choices": [
                    {"catalog_color": "whisper", "note": " the shade ", "model_filament": 3},
                    {"product_id": 1, "model_filament": 1},
                ],
                "upload_id": UPLOAD, "collection_id": 1,
            }),
        )
        .await;

    assert_eq!(answer.status, 201);
    assert_snapshot!(told("", &answer) + &desk.stored().await);
}

/// The rules are checked together, so all that is wrong is told at once.
#[tokio::test]
async fn what_breaks_the_rules_is_told_field_by_field() {
    let desk = Desk::new().await;
    uploaded(&desk, UPLOAD, 3, "3mf", DETAILS).await;
    uploaded(&desk, OTHER_UPLOAD, 4, "stl", "").await;
    collections(&desk).await;
    let choices = |choices: Value| json!({ "choices": choices });
    let of_model = |choices: Value| json!({"upload_id": UPLOAD, "choices": choices});
    let mut said = String::new();
    for wrong in [
        json!({"title": "  ", "quantity": 0, "needed_by": "2020-01-01", "link": "ftp://x/y",
               "notes": " ", "choices": []}),
        json!({"title": "\u{1f}", "quantity": 101, "link": "  ", "notes": ""}),
        json!({"quantity": -5, "link": "https://", "notes": ""}),
        json!({"link": "example.com"}),
        json!({"link": "https:/example.com"}),
        json!({"link": "http://:80/x"}),
        json!({"link": "https://user@/x"}),
        json!({"link": "javascript:alert(1)//http://x"}),
        choices(json!([{"product_id": 99}])),
        choices(json!([{"product_id": 3}])),
        choices(json!([{"catalog_color": "nothing"}, {"product_id": 3}])),
        choices(json!([{"catalog_color": "nothing"}])),
        choices(json!([{"product_id": 1, "model_filament": 1}])),
        of_model(json!([{"product_id": 1, "model_filament": 2}])),
        of_model(json!([{"product_id": 1, "model_filament": 1},
                        {"product_id": 2, "model_filament": 1}])),
        of_model(json!([{"product_id": 1, "model_filament": 1}])),
        of_model(json!([{"product_id": 1, "model_filament": 1}, {"product_id": 2}])),
        json!({"upload_id": OTHER_UPLOAD, "title": ""}),
        json!({"upload_id": "33333333-3333-4333-8333-333333333333"}),
        json!({"collection_id": 3}),
        json!({"collection_id": 99}),
    ] {
        said += &told(
            &wrong,
            &desk
                .ask(&desk.rita, Method::POST, "", &request(wrong.clone()))
                .await,
        );
    }
    assert_snapshot!(said);
    // Nothing of a refused request is saved, and the uploads are still there.
    let stored = desk.stored().await;
    assert!(stored.starts_with("print_request\n\nfilament_choice\n\nrequest_history\n\n"));
    assert_eq!(
        desk.shelf
            .server
            .count("SELECT count(*) FROM request_upload")
            .await,
        2
    );
}

/// These links are fine, and stored as they are.
#[tokio::test]
async fn a_link_only_has_to_be_of_the_web() {
    let desk = Desk::new().await;
    for link in [
        "HTTP://example.com",
        "https://user:pass@example.com:8080/a b?c#d",
        "https://[2001:db8::1]/x",
        "https://exämple.com",
        "https://example.com:x",
    ] {
        let id = desk.submitted(json!({"link": link, "notes": ""})).await;
        assert_eq!(desk.seen(&desk.rita, id).await["link"], link);
    }
}

/// What the needed-by date is compared with is the day in the server's time zone.
#[tokio::test]
async fn today_is_a_day_in_the_servers_time_zone() {
    // One of the two is always on another day than UTC.
    for zone in ["Pacific/Kiritimati", "Pacific/Pago_Pago"] {
        let desk = Desk::on(Server::start_with(&[("TZ", zone)])).await;
        let zone = jiff::tz::TimeZone::get(zone).unwrap();
        let today = jiff::Timestamp::now().to_zoned_datetime(zone).date();
        let yesterday = today.yesterday().unwrap();

        let refused = desk
            .submitting(request(json!({"needed_by": yesterday.to_string()})))
            .await;
        let id = desk
            .submitted(json!({"needed_by": today.to_string()}))
            .await;

        assert!(
            refused.contains("Needed by can't be in the past."),
            "{refused}"
        );
        let seen = desk.seen(&desk.rita, id).await;
        assert_eq!(seen["needed_by"], today.to_string());
    }
}

#[tokio::test]
async fn a_field_that_isn_t_right_is_told_as_fastapi_does() {
    let desk = Desk::new().await;
    let long = |length| "x".repeat(length);
    let many: Vec<Value> = (0..21).map(|_| json!({"product_id": 1})).collect();
    let mut said = String::new();
    for wrong in [
        json!({}),
        json!([]),
        json!({"title": null, "notes": null, "quantity": null, "needed_by": 1.5, "priority": null,
               "link": 5, "choices": null, "upload_id": 5, "collection_id": "x", "more": 1,
               "remove_file": true}),
        json!({"title": long(121), "notes": long(2001), "quantity": "2.5", "needed_by": "soon",
               "priority": "high", "link": long(2001), "choices": {}, "upload_id": "x",
               "collection_id": 1.5}),
        request(json!({"choices": many})),
        request(json!({"choices": [
            5, null, {}, {"product_id": 1, "catalog_color": "black"},
            {"product_id": "x"}, {"catalog_color": long(37), "note": long(81)},
            {"product_id": 1, "note": null, "model_filament": "x", "more": 1},
            {"product_id": null, "catalog_color": null, "note": 5},
            {"product_id": 1, "catalog_color": "black", "more": 1},
        ]})),
        request(json!({"needed_by": true})),
        request(json!({"needed_by": []})),
        request(json!({"needed_by": "2026-13-01"})),
        request(json!({"needed_by": "2026-01-01T10:00:00"})),
        request(json!({"needed_by": 1_793_523_600})),
        request(json!({"needed_by": 1e300})),
        request(json!({"needed_by": -1e300})),
        request(json!({"needed_by": "0000-01-01"})),
    ] {
        said += &desk.submitting(wrong).await;
    }
    assert_snapshot!(said);
}

/// The same day, written in several ways.
#[tokio::test]
async fn a_day_can_be_a_number_or_a_time_at_midnight() {
    let desk = Desk::new().await;
    for given in [
        json!("2199-01-05"),
        json!("2199-01-05T00:00:00"),
        json!(7_226_928_000_i64),
        json!(7_226_928_000.0),
        json!(7_226_928_000_000_i64),
        json!("7226928000"),
    ] {
        let id = desk.submitted(json!({"needed_by": given.clone()})).await;
        let seen = desk.seen(&desk.rita, id).await;
        assert_eq!(seen["needed_by"], LATER, "{given}");
    }
}

// --- Editing -----------------------------------------------------------------------------------

/// Each edit sends every field again. The history says which ones changed.
#[tokio::test]
async fn an_edit_records_what_it_changed() {
    let desk = Desk::new().await;
    collections(&desk).await;
    desk.submitted(json!({})).await;
    let mut said = String::new();
    let mut asked = request(json!({}));
    for change in [
        json!({}),
        json!({"title": " Lamp "}),
        json!({"title": "Big lamp"}),
        json!({"quantity": 2, "needed_by": LATER, "priority": "no_rush"}),
        json!({"link": "https://example.com", "notes": ""}),
        json!({"choices": [{"product_id": 1, "note": "matte"}]}),
        json!({"choices": [{"catalog_color": "black", "note": "matte"}]}),
        json!({"choices": [{"catalog_color": "black"}, {"product_id": 1}]}),
        json!({"choices": [{"product_id": 1}, {"catalog_color": "black"}]}),
        json!({"collection_id": 1}),
        json!({"collection_id": 2, "title": "Lamp"}),
        json!({"collection_id": null}),
    ] {
        asked = with(asked, change.clone());
        let answer = desk.ask(&desk.rita, Method::PATCH, "/1", &asked).await;
        let seen = done(answer);
        let newest = &seen["history"][0];
        said += &format!(
            "{change}\n  {} entries; {} {} {} {}\n",
            seen["history"].as_array().unwrap().len(),
            newest["kind"],
            newest["fields"],
            newest["from_collection"],
            newest["to_collection"],
        );
    }
    assert_snapshot!(said + &desk.stored().await);
}

/// An edit that leaves the collection out keeps it. One that changes nothing isn't one.
#[tokio::test]
async fn an_edit_without_a_change_stores_nothing() {
    let desk = Desk::new().await;
    collections(&desk).await;
    desk.submitted(json!({"collection_id": 1})).await;
    let before = desk.stored().await;

    let answer = desk
        .ask(&desk.rita, Method::PATCH, "/1", &request(json!({})))
        .await;

    assert_eq!(done(answer)["collection"]["id"], 1);
    assert_eq!(desk.stored().await, before);
}

#[tokio::test]
async fn an_edit_can_be_refused() {
    let desk = Desk::new().await;
    collections(&desk).await;
    uploaded(&desk, OTHER_UPLOAD, 4, "stl", "").await;
    let id = desk.submitted(json!({})).await;
    let mut said = String::new();
    let body = request(json!({"title": "Big lamp"}));

    said += "The Admin\n";
    said += &told("", &desk.ask(&desk.admin, Method::PATCH, "/1", &body).await);
    for wrong in [
        json!({"title": "", "choices": []}),
        json!({"upload_id": OTHER_UPLOAD}),
        json!({"title": "Big lamp", "collection_id": 3}),
        json!({"remove_file": null, "collection_id": "x"}),
        json!({"remove_file": 5}),
    ] {
        let body = request(wrong.clone());
        said += &told(
            wrong,
            &desk.ask(&desk.rita, Method::PATCH, "/1", &body).await,
        );
    }
    for status in ["approved", "cancelled"] {
        desk.put_in(id, status).await;
        said += &told(
            status,
            &desk.ask(&desk.rita, Method::PATCH, "/1", &body).await,
        );
    }
    assert_snapshot!(said);
    assert_eq!(desk.seen(&desk.rita, id).await["title"], "Lamp");
}

/// A filament that was chosen when it was there may stay when it isn't any more.
#[tokio::test]
async fn a_filament_chosen_before_isn_t_checked_again() {
    let desk = Desk::new().await;
    let choices = json!([{"product_id": 1}, {"catalog_color": "jade"}]);
    desk.submitted(json!({ "choices": choices })).await;
    desk.sql(
        "UPDATE spool SET state = 'empty' WHERE product_id = 1;
         DELETE FROM catalog_size WHERE variant_uuid = 'jade';
         DELETE FROM catalog_variant WHERE uuid = 'jade'",
    )
    .await;
    let mut said = String::new();
    for choices in [
        json!([{"catalog_color": "jade", "note": "for the foot"}, {"product_id": 1}]),
        json!([{"product_id": 1}, {"product_id": 3}]),
        json!([{"catalog_color": "jade"}, {"catalog_color": "nothing"}]),
    ] {
        let body = request(json!({ "choices": choices }));
        said += &told(
            choices,
            &desk.ask(&desk.rita, Method::PATCH, "/1", &body).await,
        );
    }
    assert_snapshot!(said + &desk.stored().await);
}

/// The file that an edit takes away is deleted once the edit is saved.
#[tokio::test]
async fn a_model_file_can_be_replaced_and_removed() {
    let desk = Desk::new().await;
    uploaded(&desk, UPLOAD, 3, "3mf", DETAILS).await;
    let assigned = json!([
        {"product_id": 1, "model_filament": 1}, {"product_id": 2, "model_filament": 3},
    ]);
    let with_file = json!({"upload_id": UPLOAD, "choices": assigned, "notes": ""});
    desk.submitted(with_file).await;
    let mut said = String::new();
    let mut edit = async |change: Value| {
        let body = request(change.clone());
        let answer = desk.ask(&desk.rita, Method::PATCH, "/1", &body).await;
        said += &told(&change, &answer);
        said += &format!("{:?}\n\n", kept(&desk));
    };

    // The file is kept, and so are its rules.
    edit(json!({"notes": "", "choices": [{"product_id": 1, "model_filament": 1}]})).await;
    edit(json!({"notes": "", "choices": assigned, "title": "Hall lamp"})).await;
    uploaded(&desk, OTHER_UPLOAD, 3, "stl", "").await;
    edit(json!({"notes": "", "upload_id": OTHER_UPLOAD, "choices": assigned})).await;
    edit(json!({"notes": "", "upload_id": OTHER_UPLOAD})).await;
    edit(json!({"notes": "", "remove_file": true})).await;
    edit(json!({"notes": "In my folder", "remove_file": true})).await;

    assert_snapshot!(said);
    assert_snapshot!(
        "a_model_file_can_be_replaced_and_removed.stored",
        desk.stored().await
    );
}

/// A file that has gone from the disk is shown as missing, and is no model any more.
#[tokio::test]
async fn a_missing_file_is_no_model() {
    let desk = Desk::new().await;
    uploaded(&desk, UPLOAD, 3, "stl", "").await;
    desk.submitted(json!({"upload_id": UPLOAD, "notes": ""}))
        .await;
    let there = desk.seen(&desk.rita, 1).await["file"].clone();
    for name in kept(&desk) {
        fs::remove_file(files(&desk).join(name)).unwrap();
    }

    let gone = desk.seen(&desk.rita, 1).await["file"].clone();
    let body = request(json!({"notes": ""}));
    let edited = desk.ask(&desk.rita, Method::PATCH, "/1", &body).await;

    assert_json_snapshot!([there, gone, edited.json()]);
}

// --- Priority ----------------------------------------------------------------------------------

#[tokio::test]
async fn an_editor_changes_the_priority_of_an_open_request() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let token = desk.shelf.server.machine_token("editor").await;
    let mut said = String::new();
    for body in [
        json!({}),
        json!({"priority": "high"}),
        json!({"priority": "normal"}),
        json!({"priority": "urgent"}),
        json!({"priority": "urgent", "more": 1}),
    ] {
        let answer = desk
            .ask(&desk.editor, Method::POST, "/1/priority", &body)
            .await;
        said += &told(body, &answer);
    }
    let body = json!({"priority": "no_rush"});
    let by_token = desk
        .ask_with_token(&token, Method::POST, "/1/priority", &body)
        .await;
    said += &told("a token", &by_token);
    for status in ["failed", "picked_up", "rejected", "cancelled"] {
        desk.put_in(id, status).await;
        let answer = desk
            .ask(&desk.editor, Method::POST, "/1/priority", &body)
            .await;
        said += &format!("{status}: {} ", answer.status);
        said += answer.json()["detail"].as_str().unwrap_or("");
        said += "\n";
    }
    assert_snapshot!(said + &desk.stored().await);
}
