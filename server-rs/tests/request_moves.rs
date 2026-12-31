//! Moving a print request along the pipeline: who makes which move, what a move asks for, and
//! what it does to the filament that is held.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::send_together;
use support::requests::{
    APPROVED, CANCELLED, DONE, Desk, FAILED, PICKED_UP, PRINTING, QUEUED, REJECTED, REQUESTS,
    STATUSES, SUBMITTED, WAITING, with,
};
use support::shelf::{done, refused, told};

/// What a request looks like after a move, without what the detail's own tests show.
fn short(request: &Value) -> String {
    let history = request["history"].as_array().unwrap();
    let entries = history.iter().rev().map(|entry| {
        let who = entry["username"]
            .as_str()
            .or(entry["token_name"].as_str())
            .unwrap_or("-");
        let automatic = if entry["automatic"] == true {
            " (automatic)"
        } else {
            ""
        };
        let note = entry["note"].as_str().map(|note| format!(" {note:?}"));
        let to = entry["to_value"].as_str().unwrap_or("-");
        format!(
            "\n    {} {who} {to}{automatic}{}",
            entry["kind"].as_str().unwrap(),
            note.unwrap_or_default()
        )
    });
    let choices = request["choices"].as_array().unwrap().iter().map(|choice| {
        let holds: Vec<String> = choice["holds"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|hold| format!("{}: {} g", hold["spool_id"], hold["grams"]))
            .collect();
        format!(
            "\n    {} g, short {}, holds [{}]",
            choice["grams"],
            choice["short_g"],
            holds.join(", ")
        )
    });
    format!(
        "  {}{}{}\n",
        request["status"].as_str().unwrap(),
        entries.collect::<String>(),
        choices.collect::<String>()
    )
}

// --- Who makes which move ----------------------------------------------------------------------

/// Every pair of statuses, for each kind of caller. Those that aren't listed are refused.
#[tokio::test]
async fn the_pipeline_says_who_makes_which_move() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let choice = desk.choices(id).await[0];
    // An Admin's own request is another matter.
    desk.sql("UPDATE user SET requester = 1 WHERE username IN ('admin', 'editor')")
        .await;
    let mut said = String::new();
    for (name, session, owner) in [
        ("an Admin", &desk.admin, 3),
        ("an Editor", &desk.editor, 3),
        ("the requester", &desk.rita, 3),
        ("an Admin who asked for it", &desk.admin, 2),
        ("an Editor who asked for it", &desk.editor, 1),
    ] {
        said += &format!("{name}\n");
        for (from, to) in STATUSES
            .iter()
            .flat_map(|from| STATUSES.map(|to| (*from, to)))
        {
            desk.sql(format!(
                "DELETE FROM request_history; DELETE FROM spool_hold;
                 UPDATE print_request SET status = '{from}', requester_id = {owner}"
            ))
            .await;
            let grams = if to == APPROVED || (from, to) == (FAILED, QUEUED) {
                json!({"grams": {choice.to_string(): 5}})
            } else {
                json!({})
            };
            let answer = desk.moving(session, id, from, to, grams).await;
            match refused_or_status(&answer) {
                Ok(status) => said += &format!("  {from} -> {to}: {status}\n"),
                Err(why) if why == "403 You can't move this request to that status." => {}
                Err(why) => said += &format!("  {from} -> {to}: {why}\n"),
            }
        }
    }
    assert_snapshot!(said);
}

fn refused_or_status(answer: &support::answer::Answer) -> Result<String, String> {
    if answer.status == 200 {
        return Ok(answer.json()["status"].as_str().unwrap().to_owned());
    }
    let (status, why) = refused(answer);
    Err(format!("{status} {why}"))
}

/// The caller's status is an old one. That counts before anything else.
#[tokio::test]
async fn a_move_from_an_old_status_is_refused() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.put_in(id, QUEUED).await;

    let answer = desk
        .moving(
            &desk.rita,
            id,
            APPROVED,
            REJECTED,
            json!({"note": "x".repeat(501)}),
        )
        .await;

    let why = "This request has changed. Reload to see it.";
    assert_eq!(refused(&answer), (409, why.to_owned()));
}

/// Two people approve at the same moment: only one of them does. The Python server, which read
/// the status before it had its turn to write, let all of them.
#[tokio::test]
async fn a_move_is_made_once() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let grams = desk.grams(id, &[400]).await;
    let body = json!({"from_status": SUBMITTED, "to_status": APPROVED, "grams": grams});
    let path = format!("{REQUESTS}/{id}/moves");
    let approve = || {
        let server = &desk.shelf.server;
        server.write(Method::POST, &path, &desk.admin).json(&body)
    };

    let statuses = send_together([approve(), approve(), approve(), approve()]).await;

    assert_eq!(statuses, [200, 409, 409, 409]);
    assert_eq!(desk.holds().await, "1: 1 300 g, 1: 2 100 g");
}

#[tokio::test]
async fn a_body_that_isn_t_right_is_told_as_fastapi_does() {
    let desk = Desk::new().await;
    desk.submitted(json!({})).await;
    let photo = "11111111-1111-4111-8111-111111111111";
    let many: serde_json::Map<String, Value> =
        (0..21).map(|id| (id.to_string(), json!(1))).collect();
    let good = json!({"from_status": SUBMITTED, "to_status": CANCELLED});
    let mut said = String::new();
    for wrong in [
        json!({}),
        json!({"from_status": "new", "to_status": null, "note": null, "photo_ids": null,
               "grams": null, "more": 1}),
        with(
            good.clone(),
            json!({"note": 5, "photo_ids": ["x", 5, photo], "grams": []}),
        ),
        with(
            good.clone(),
            json!({"photo_ids": [photo, photo, photo, photo, photo]}),
        ),
        with(
            good.clone(),
            json!({"grams": {"x": 1, "1": "x", "2": null, "3": 1.5, "": 1, "4": 1}}),
        ),
        with(good, json!({ "grams": many })),
    ] {
        let answer = desk.ask(&desk.rita, Method::POST, "/1/moves", &wrong).await;
        said += &told(wrong, &answer);
    }
    let path = desk
        .ask(&desk.rita, Method::POST, "/x/moves", &json!({}))
        .await;
    assert_snapshot!(said + &told("/x/moves", &path));
}

// --- Notes and reasons -------------------------------------------------------------------------

#[tokio::test]
async fn some_moves_need_a_reason() {
    let desk = Desk::new().await;
    desk.sql("UPDATE user SET requester = 1 WHERE username IN ('admin', 'editor')")
        .await;
    let theirs = desk.submitted(json!({})).await;
    let own = desk.submitted_by(&desk.admin, json!({})).await;
    let long = "x".repeat(501);
    let exact = format!(" {} ", "é".repeat(500));
    let mut said = String::new();
    for (id, from, to, note) in [
        (theirs, SUBMITTED, REJECTED, ""),
        (theirs, SUBMITTED, REJECTED, " \u{1f}\n"),
        (theirs, SUBMITTED, REJECTED, &long),
        (theirs, SUBMITTED, REJECTED, " Too big. "),
        (theirs, SUBMITTED, CANCELLED, ""),
        (theirs, QUEUED, CANCELLED, " "),
        (theirs, FAILED, CANCELLED, ""),
        (theirs, QUEUED, CANCELLED, "Out of time"),
        (theirs, QUEUED, PRINTING, ""),
        (theirs, QUEUED, PRINTING, &long),
        (theirs, DONE, PICKED_UP, &exact),
        // Someone who takes back their own needs none.
        (own, SUBMITTED, REJECTED, ""),
        (own, SUBMITTED, CANCELLED, ""),
        (own, FAILED, CANCELLED, ""),
        (own, APPROVED, CANCELLED, "Changed my mind"),
    ] {
        desk.sql("DELETE FROM request_history").await;
        desk.put_in(id, from).await;
        let shown = if note.len() > 20 { "(long)" } else { note };
        said += &format!("{id} {from} -> {to} {shown:?}\n");
        let answer = desk
            .moving(&desk.admin, id, from, to, json!({ "note": note }))
            .await;
        said += &match answer.status {
            200 => {
                let entry = answer.json()["history"][0]["note"].clone();
                let characters = entry.as_str().map_or(0, |note| note.chars().count());
                if characters > 20 {
                    format!("  noted {characters} characters\n")
                } else {
                    format!("  noted {entry}\n")
                }
            }
            _ => format!("  {:?}\n", refused(&answer)),
        };
    }
    assert_snapshot!(said);
}

// --- Approving ---------------------------------------------------------------------------------

/// Open spools first, then the one with the least left.
#[tokio::test]
async fn approving_holds_the_filament_and_queues_the_request() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;

    let approved = desk.approved(id, &[900]).await;

    assert_snapshot!(short(&approved) + &desk.stored().await);
}

/// What there is, is held all the same. A color that no product has gets one, for the shopping
/// list.
#[tokio::test]
async fn approving_without_enough_filament_waits_for_it() {
    let desk = Desk::new().await;
    let id = desk
        .submitted(json!({"choices": [
            {"product_id": 1}, {"catalog_color": "black"}, {"catalog_color": "jade"},
            {"catalog_color": "cream"}, {"product_id": 2}, {"product_id": 4},
        ]}))
        .await;

    let approved = desk.approved(id, &[1000, 400, 250, 10, 20, 500]).await;

    let stored = desk.shelf.stored(&["product"]).await;
    assert_snapshot!(short(&approved) + &desk.stored().await + &stored);
}

/// The catalog can lose a color before its request is approved.
#[tokio::test]
async fn a_color_that_has_left_the_catalog_is_only_short() {
    let desk = Desk::new().await;
    let id = desk
        .submitted(json!({"choices": [{"catalog_color": "jade"}]}))
        .await;
    desk.sql(
        "DELETE FROM catalog_size WHERE variant_uuid = 'jade';
         DELETE FROM catalog_variant WHERE uuid = 'jade'",
    )
    .await;

    let approved = desk.approved(id, &[100]).await;

    assert_eq!(approved["status"], WAITING);
    assert_eq!(approved["choices"][0]["short_g"], 100);
    let products = desk
        .shelf
        .server
        .count("SELECT count(*) FROM product")
        .await;
    assert_eq!(products, 4);
}

/// A token makes the product too, under its own name.
#[tokio::test]
async fn a_token_approves_under_its_name() {
    let desk = Desk::new().await;
    let id = desk
        .submitted(json!({"choices": [{"catalog_color": "jade"}]}))
        .await;
    let choice = desk.choices(id).await[0];
    let admin = desk.shelf.server.machine_token("admin").await;
    let body = json!({
        "from_status": SUBMITTED, "to_status": APPROVED, "grams": {choice.to_string(): 5},
    });

    let answer = desk
        .ask_with_token(&admin, Method::POST, "/1/moves", &body)
        .await;

    let stored = desk.shelf.stored(&["product", "request_history"]).await;
    assert_snapshot!(short(&done(answer)) + &stored);
}

/// Nothing of a refused move is stored.
#[tokio::test]
async fn approving_needs_the_grams_of_each_filament() {
    let desk = Desk::new().await;
    let id = desk
        .submitted(json!({"choices": [{"product_id": 1}, {"catalog_color": "jade"}]}))
        .await;
    let before = desk.stored().await;
    let mut said = String::new();
    for grams in [
        json!({}),
        json!({"1": 5}),
        json!({"1": 0, "2": 100_001}),
        json!({"1": -5}),
        json!({"1": 5, "2": 5, "3": 5}),
        json!({"9": 0}),
    ] {
        let answer = desk
            .moving(
                &desk.admin,
                id,
                SUBMITTED,
                APPROVED,
                json!({"grams": grams}),
            )
            .await;
        said += &told(grams, &answer);
    }
    assert_eq!(desk.stored().await, before);
    let most = desk.approved(id, &[1, 100_000]).await;
    assert_snapshot!(said + &short(&most));

    let elsewhere = desk
        .moving(&desk.admin, id, WAITING, QUEUED, json!({"grams": {"1": 5}}))
        .await;
    let why = r#"{"problems":{"grams":"Grams are given only when approving or reprinting."}}"#;
    assert_eq!(refused(&elsewhere), (422, why.to_owned()));
    assert_eq!(desk.seen(&desk.admin, id).await["status"], WAITING);
}

/// Grams that another request holds aren't promised twice.
#[tokio::test]
async fn a_second_request_gets_what_is_left() {
    let desk = Desk::new().await;
    let first = desk.submitted(json!({})).await;
    let second = desk.submitted(json!({})).await;

    desk.approved(first, &[1000]).await;
    let approved = desk.approved(second, &[500]).await;

    assert_eq!(approved["status"], WAITING);
    assert_eq!(approved["choices"][0]["short_g"], 200);
    assert_eq!(desk.holds().await, "1: 1 300 g, 1: 2 700 g, 2: 2 300 g");
}

// --- Letting go, and printing again ------------------------------------------------------------

/// Done, Failed and Cancelled let go of the filament, and the marks on printers.
#[tokio::test]
async fn a_request_that_is_over_lets_go_of_its_filament() {
    let mut said = String::new();
    for (from, to) in [(PRINTING, DONE), (PRINTING, FAILED), (QUEUED, CANCELLED)] {
        let desk = Desk::new().await;
        let id = desk.submitted(json!({})).await;
        desk.approved(id, &[400]).await;
        desk.sql(format!(
            "INSERT INTO next_to_print (printer_id, request_id, printer_name, marked_at)
             VALUES (1, {id}, 'P1S', '2026-11-01 08:00:00.000000')"
        ))
        .await;
        if from == PRINTING {
            desk.moved(id, QUEUED, PRINTING, json!({})).await;
        }
        assert_eq!(desk.holds().await, "1: 1 300 g, 1: 2 100 g");

        desk.moved(id, from, to, json!({"note": "Because"})).await;

        let marks = "SELECT count(*) FROM next_to_print";
        assert_eq!(desk.shelf.server.count(marks).await, 0);
        said += &format!("{from} -> {to}: {}\n", desk.holds().await);
    }
    assert_snapshot!(said);
}

/// The filament that one request lets go of goes to the next at once.
#[tokio::test]
async fn filament_that_is_let_go_goes_to_a_request_that_waits() {
    let desk = Desk::new().await;
    let first = desk.submitted(json!({})).await;
    let second = desk.submitted(json!({"title": "Second"})).await;
    desk.approved(first, &[1300]).await;
    desk.approved(second, &[500]).await;

    desk.moving(&desk.rita, first, QUEUED, CANCELLED, json!({}))
        .await;

    let seen = desk.seen(&desk.admin, second).await;
    assert_snapshot!(short(&seen));
}

/// It is the same request, in its next attempt.
#[tokio::test]
async fn a_failed_request_is_printed_again() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.approved(id, &[400]).await;
    desk.sql("UPDATE print_request SET job_count = 7").await;
    let mut said = String::new();
    for (grams, note) in [(500, "Again"), (2000, ""), (100, "Third")] {
        desk.put_in(id, PRINTING).await;
        desk.moved(id, PRINTING, FAILED, json!({})).await;
        let body = json!({"grams": desk.grams(id, &[grams]).await, "note": note});
        let answer = desk.moving(&desk.editor, id, FAILED, QUEUED, body).await;
        let seen = done(answer);
        said += &format!("attempt {}, {} jobs\n", seen["attempt"], seen["job_count"]);
        said += &short(&seen);
    }
    desk.put_in(id, FAILED).await;
    for (to, grams) in [
        (QUEUED, json!({})),
        (QUEUED, json!({"1": 0})),
        (WAITING, json!({"1": 5})),
    ] {
        let answer = desk
            .moving(&desk.admin, id, FAILED, to, json!({"grams": grams}))
            .await;
        said += &told(format!("{to} {grams}"), &answer);
    }
    assert_snapshot!(said);
}

// --- Photos ------------------------------------------------------------------------------------

const PHOTOS: [&str; 5] = [
    "11111111-1111-4111-8111-111111111111",
    "22222222-2222-4222-8222-222222222222",
    "33333333-3333-4333-8333-333333333333",
    "44444444-4444-4444-8444-444444444444",
    "55555555-5555-4555-8555-555555555555",
];

/// Photos that `admin` uploaded, as the upload route leaves them, but the last is the Editor's.
async fn uploaded(desk: &Desk) {
    for (number, id) in PHOTOS.iter().enumerate() {
        let (id, user) = (id.replace('-', ""), if number == 4 { 1 } else { 2 });
        desk.sql(format!(
            "INSERT INTO request_photo (id, stored_name, email_stored_name, uploaded_by,
                                        uploaded_at, file_name)
             VALUES ('{id}', 'full-{number}', 'email-{number}', {user},
                     '2026-11-01 08:00:0{number}.000000', 'photo {number}.jpg')"
        ))
        .await;
    }
}

#[tokio::test]
async fn photos_are_saved_with_the_move_to_done() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.put_in(id, PRINTING).await;
    uploaded(&desk).await;
    // In another order than they were uploaded, and one twice.
    let photos = json!([PHOTOS[2], PHOTOS[0], PHOTOS[2]]);

    let moved = desk
        .moved(id, PRINTING, DONE, json!({"photo_ids": photos}))
        .await;

    let stored = desk.shelf.stored(&["request_photo", "request_history"]);
    assert_snapshot!(short(&moved) + &moved["photos"].to_string() + "\n" + &stored.await);
}

#[tokio::test]
async fn photos_can_be_refused() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.submitted(json!({})).await;
    uploaded(&desk).await;
    desk.sql(
        "UPDATE request_photo SET request_id = 1 WHERE stored_name = 'full-0';
         UPDATE request_photo SET request_id = 2 WHERE stored_name = 'full-3'",
    )
    .await;
    let mut said = String::new();
    let unknown = "99999999-9999-4999-8999-999999999999";
    for (from, to, photos) in [
        (QUEUED, PRINTING, vec![PHOTOS[1]]),
        (PRINTING, FAILED, vec![unknown]),
        (PRINTING, DONE, vec![PHOTOS[1], unknown]),
        // The Editor's, and another request's.
        (PRINTING, DONE, vec![PHOTOS[4]]),
        (PRINTING, DONE, vec![PHOTOS[3]]),
    ] {
        desk.put_in(id, from).await;
        let body = json!({ "photo_ids": photos });
        let answer = desk.moving(&desk.admin, id, from, to, body).await;
        said += &told(format!("{from} -> {to}"), &answer);
        assert_eq!(desk.seen(&desk.admin, id).await["status"], from);
    }
    // It has one, and there are too many with these four.
    desk.sql(
        "UPDATE request_photo SET request_id = NULL, uploaded_by = 2 WHERE request_id IS NOT 1",
    )
    .await;
    let body = json!({"photo_ids": &PHOTOS[1..]});
    let answer = desk.moving(&desk.admin, id, PRINTING, DONE, body).await;
    said += &told("five", &answer);
    let admin = desk.shelf.server.machine_token("admin").await;
    let body = json!({
        "from_status": PRINTING, "to_status": DONE, "photo_ids": [PHOTOS[1]],
    });
    let answer = desk
        .ask_with_token(&admin, Method::POST, "/1/moves", &body)
        .await;
    said += &told("a token has no uploads", &answer);
    assert_snapshot!(said);
}
