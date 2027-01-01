//! Suggestions for the shopping list: anyone's, until an Editor adds or dismisses it, and the
//! emails and phone notifications about them.

mod support;

use std::time::Duration;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::fake_mail::{FakeMail, Refuse};
use support::fake_push::FakePush;
use support::phones::{FcmPhone, WebPushPhone};
use support::program::ADMIN_TOKEN;
use support::server::Server;
use support::service_account::ServiceAccount;
use support::shelf::{PRODUCTS, Shelf, done, told};

const LIST: &str = "/api/v1/shopping-list";
const SUGGESTIONS: &str = "/api/v1/shopping-list/suggestions";
const TABLES: [&str; 4] = [
    "shopping_suggestion",
    "shopping_hand_reason",
    "shopping_history",
    "product",
];

async fn suggest(shelf: &Shelf, session: &str, body: Value) -> Answer {
    shelf.by(session, Method::POST, SUGGESTIONS, body).await
}

async fn decide(shelf: &Shelf, id: i64, how: &str) -> Answer {
    let path = format!("{SUGGESTIONS}/{id}/{how}");
    shelf.post(&path, json!({})).await
}

/// The open suggestions, and the items on the list, each on a line.
fn brief(list: &Value) -> String {
    let mut text = String::new();
    for suggestion in list["suggestions"].as_array().unwrap() {
        text += &format!(
            "suggestion {}: {} of {} by {}\n",
            suggestion["id"],
            suggestion["spools"],
            match &suggestion["product"] {
                Value::Null => suggestion["catalog_color"].to_string(),
                product => product["display_name"].to_string(),
            },
            suggestion["by"]
        );
    }
    let lines = list["lines"].as_array().unwrap().iter();
    let items = lines.flat_map(|line| line["items"].as_array().unwrap());
    for item in items.chain(list["not_in_catalog"].as_array().unwrap()) {
        text += &format!("{}: {}\n", item["product"]["display_name"], item["need"]);
        for entry in item["shopping_history"].as_array().unwrap() {
            let (action, spools, by) = (&entry["action"], &entry["spools"], &entry["by"]);
            text += &format!("  {action} {spools} by {by}\n");
        }
    }
    text
}

// --- Suggesting and deciding -------------------------------------------------------------------

/// It counts for nothing yet.
#[tokio::test]
async fn a_viewer_suggests_a_product_or_a_color() {
    let shelf = Shelf::with_catalog().await;
    let viewer = shelf.server.session("viewer").await;
    let mine = shelf.product_made("Mine", "PLA", "FFFFFFFF").await;
    let path = format!("{PRODUCTS}/{mine}");
    done(shelf.patch(&path, json!({"catalog_color": "jade"})).await);

    for body in [
        json!({"product_id": mine, "spools": 1}),
        // It has a product, so that one is suggested.
        json!({"catalog_color": "jade", "spools": 2}),
        json!({"catalog_color": "whisper", "spools": 3}),
        json!({"catalog_color": "black", "spools": 999}),
    ] {
        let list = done(suggest(&shelf, &viewer, body).await);
        assert_eq!(list, shelf.read(LIST).await);
    }
    // Black leaves the catalog.
    let gone = "DELETE FROM catalog_size WHERE variant_uuid = 'black';
                DELETE FROM catalog_variant WHERE uuid = 'black'";
    shelf.server.sql(gone).await;

    let request = shelf.server.get(LIST).header("Cookie", cookie(&viewer));
    let list = send(request).await;
    assert_json_snapshot!(list.json_without(&["at", "linked_at"]));
    assert_snapshot!(shelf.stored(&TABLES).await);
}

/// Everyone who is signed in, and machine tokens; no one else.
#[tokio::test]
async fn who_may_read_the_list_and_suggest() {
    let shelf = Shelf::new().await;
    shelf.product_made("Black", "PLA", "000000FF").await;
    let viewer = shelf.server.session("viewer").await;
    let token = shelf.server.machine_token("viewer").await;
    let body = json!({"product_id": 1, "spools": 1});
    let mut said = String::new();

    for (method, path) in [
        (Method::GET, "/api/v1/catalog"),
        (Method::GET, LIST),
        (Method::POST, SUGGESTIONS),
    ] {
        let request = || shelf.server.request(method.clone(), path).json(&body);
        let signed_in = || request().header("Cookie", cookie(&viewer));
        for (who, request) in [
            (
                "a viewer",
                signed_in().header("X-Requested-With", "rollcall"),
            ),
            ("a page on another site", signed_in()),
            ("a token", request().bearer_auth(&token)),
            (
                "a token from outside",
                request()
                    .bearer_auth(&token)
                    .header("X-Forwarded-For", "203.0.113.7"),
            ),
            ("a scanner", request().bearer_auth(&shelf.scanner)),
            ("an unknown token", request().bearer_auth("rcm_unknown")),
            ("nobody", request()),
        ] {
            let answer = send(request).await;
            let text = if answer.status == 200 {
                ""
            } else {
                &answer.text
            };
            said += &format!("{method} {path} by {who}: {} {text}\n", answer.status);
        }
    }

    assert_snapshot!(said);
}

/// What was suggested first is first, whenever it was stored.
#[tokio::test]
async fn suggestions_wait_the_oldest_first() {
    let shelf = Shelf::new().await;
    shelf.product_made("Black", "PLA", "000000FF").await;
    let sql = "INSERT INTO shopping_suggestion (product_id, spools, status, suggested_at) VALUES
               (1, 1, 'open', '2026-11-02 08:00:00.000000'),
               (1, 2, 'open', '2026-11-01 08:00:00.000000'),
               (1, 3, 'added', '2026-10-01 08:00:00.000000'),
               (1, 4, 'dismissed', '2026-10-01 08:00:00.000000'),
               (1, 5, 'open', '2026-11-01 08:00:00.000000')";
    shelf.server.sql(sql).await;

    assert_snapshot!(brief(&shelf.read(LIST).await));
}

/// Added, it is a reason by who added it. A color gets its product only then, whose history
/// starts with the suggestion.
#[tokio::test]
async fn a_suggestion_is_added() {
    let shelf = Shelf::with_catalog().await;
    let viewer = shelf.server.session("viewer").await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;
    let mut said = String::new();
    for body in [
        json!({"product_id": black, "spools": 1}),
        json!({"catalog_color": "jade", "spools": 2}),
        json!({"catalog_color": "jade", "spools": 3}),
    ] {
        done(suggest(&shelf, &viewer, body).await);
    }

    for id in 1..=3 {
        let list = done(decide(&shelf, id, "add").await);
        assert_eq!(list, shelf.read(LIST).await);
        said += &format!("{}\n", brief(&list));
    }

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&TABLES).await);
}

#[tokio::test]
async fn a_suggestion_is_dismissed() {
    let shelf = Shelf::with_catalog().await;
    let viewer = shelf.server.session("viewer").await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;
    for body in [
        json!({"product_id": black, "spools": 1}),
        json!({"catalog_color": "jade", "spools": 2}),
        json!({"catalog_color": "cream", "spools": 3}),
    ] {
        done(suggest(&shelf, &viewer, body).await);
    }
    // It has a product since.
    let hand = json!({"catalog_color": "cream", "spools": 1});
    done(shelf.post(&format!("{LIST}/hand-reasons"), hand).await);
    let mut said = String::new();

    for id in 1..=3 {
        let list = done(decide(&shelf, id, "dismiss").await);
        assert_eq!(list, shelf.read(LIST).await);
        said += &format!("{}\n", brief(&list));
    }

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&TABLES).await);
}

/// By name, also once it is revoked.
#[tokio::test]
async fn a_token_suggests_and_decides() {
    let shelf = Shelf::new().await;
    shelf.product_made("Black", "PLA", "000000FF").await;
    let viewer = shelf.server.machine_token("viewer").await;
    let editor = shelf.server.machine_token("editor").await;
    let before = "INSERT INTO shopping_suggestion (product_id, spools, status, suggested_at)
                  VALUES (1, 9, 'open', '2026-11-01 08:00:00.000000')";
    shelf.server.sql(before).await;
    let by = async |token: &str, path: &str, body: Value| {
        let request = shelf.server.request(Method::POST, path).bearer_auth(token);
        done(send(request.json(&body)).await)
    };

    let mut said = String::new();
    for token in [&viewer[..], ADMIN_TOKEN] {
        let body = json!({"product_id": 1, "spools": 2});
        said += &brief(&by(token, SUGGESTIONS, body).await);
    }
    by(&editor, &format!("{SUGGESTIONS}/2/add"), json!({})).await;
    by(&editor, &format!("{SUGGESTIONS}/3/dismiss"), json!({})).await;
    let revoke = "UPDATE machine_token SET revoked_at = '2026-11-01 08:00:00.000000'";
    shelf.server.sql(revoke).await;
    said += &format!("\n{}", brief(&shelf.read(LIST).await));

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&TABLES).await);
}

#[tokio::test]
async fn what_can_t_be_suggested_or_decided_is_refused() {
    let shelf = Shelf::with_catalog().await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;
    let mut said = String::new();
    for body in [
        json!({"product_id": 99, "spools": 1}),
        json!({"catalog_color": "gone", "spools": 1}),
        json!({"spools": 1}),
        json!({"product_id": black, "catalog_color": "jade", "spools": 1}),
        json!({"product_id": black, "spools": 0}),
        json!({"product_id": black, "spools": 1000, "x": 1}),
    ] {
        let answer = suggest(&shelf, &shelf.editor, body.clone()).await;
        said += &told(&body, &answer);
    }
    let body = json!({"product_id": black, "spools": 1});
    done(suggest(&shelf, &shelf.editor, body).await);
    let body = json!({"catalog_color": "cream", "spools": 1});
    done(suggest(&shelf, &shelf.editor, body).await);
    done(decide(&shelf, 1, "add").await);
    let gone = "DELETE FROM catalog_size WHERE variant_uuid = 'cream';
                DELETE FROM catalog_variant WHERE uuid = 'cream'";
    shelf.server.sql(gone).await;
    for how in ["add", "dismiss"] {
        for id in ["1", "2", "99", "x"] {
            let path = format!("{SUGGESTIONS}/{id}/{how}");
            said += &told(format!("{id}/{how}"), &shelf.post(&path, json!([])).await);
        }
    }

    assert_snapshot!(said);
}

// --- Telling the Editors -----------------------------------------------------------------------

const PUBLIC_URL: (&str, &str) = ("PUBLIC_URL", "https://rollcall.example.com");

/// People with an address, and what they chose about suggestions by email: SQL.
fn people(people: &[(&str, &str, Option<bool>)]) -> String {
    let mut sql = String::new();
    for (name, role, choice) in people {
        sql += &format!(
            "INSERT INTO user (username, password_hash, role, password_changed_at, created_at,
                               email)
             VALUES ('{name}', 'none', '{role}', '2026-11-01 08:00:00.000000',
                     '2026-11-01 08:00:00.000000', '{name}@example.com');"
        );
        if let Some(on) = choice {
            sql += &choose(name, "email", *on);
        }
    }
    sql
}

fn choose(name: &str, channel: &str, on: bool) -> String {
    format!(
        "INSERT INTO notification_choice (user_id, kind, channel, \"on\")
         SELECT id, 'suggestion', '{channel}', {on} FROM user WHERE username = '{name}';"
    )
}

/// Time for a notification that must not come.
async fn a_moment() {
    tokio::time::sleep(Duration::from_millis(700)).await;
}

/// The text and the HTML as they are sent. The link never has the address that the browser
/// asked for.
#[tokio::test]
async fn an_editor_is_emailed_about_a_suggestion() {
    let mail = FakeMail::start();
    let settings = [&mail.settings()[..], &[PUBLIC_URL]].concat();
    let shelf = Shelf::on(Server::start_with(&settings)).await;
    shelf.server.sql(include_str!("seeds/catalog.sql")).await;
    let sql = people(&[("eddie", "editor", Some(true))]);
    shelf.server.sql(&sql).await;
    let name = "Black <b>\"&' é";
    let black = shelf.product_made(name, "PLA", "000000FF").await;
    let mut said = String::new();

    for (number, who, body) in [
        (1, "viewer", json!({"product_id": black, "spools": 2})),
        (2, "viewer", json!({"catalog_color": "jade", "spools": 1})),
        (3, "token", json!({"product_id": black, "spools": 1})),
    ] {
        let request = shelf.server.request(Method::POST, SUGGESTIONS);
        let request = if who == "token" {
            request.bearer_auth(ADMIN_TOKEN)
        } else {
            if number == 1 {
                shelf.server.session("viewer").await;
            }
            request
                .header("Cookie", cookie("viewer-session"))
                .header("X-Requested-With", "rollcall")
        };
        done(send(request.header("Host", "evil.example").json(&body)).await);
        support::waiting::wait_until("the email", || mail.emails().len() == number).await;
        let email = mail.emails().pop().unwrap();
        assert_eq!(email.to, ["eddie@example.com"]);
        said += &format!(
            "{}\n---\n{}---\n{}\n\n",
            email.subject(),
            email.text().replace('\r', ""),
            email.html()
        );
    }

    assert_snapshot!(said);
}

#[tokio::test]
async fn an_email_has_no_link_without_the_public_url() {
    let mail = FakeMail::start();
    let shelf = Shelf::on(Server::start_with(&mail.settings())).await;
    shelf
        .server
        .sql(&people(&[("boss", "admin", Some(true))]))
        .await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;

    let body = json!({"product_id": black, "spools": 1});
    done(suggest(&shelf, &shelf.editor, body).await);

    let [email] = mail.wait_for().await;
    assert_snapshot!(format!("{}{}", email.text(), email.html()));
}

/// Editors and Admins who chose it, but never who suggested it.
#[tokio::test]
async fn who_is_emailed() {
    let mail = FakeMail::start();
    let shelf = Shelf::on(Server::start_with(&mail.settings())).await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;
    let mut sql = people(&[
        ("zoe", "admin", Some(true)),
        ("eddie", "editor", Some(true)),
        ("quiet_admin", "admin", None),
        ("quiet_editor", "editor", None),
        ("off", "editor", Some(false)),
        ("no_address", "admin", Some(true)),
        ("disabled", "admin", Some(true)),
        // From when they were an Editor.
        ("viewer", "viewer", Some(true)),
    ]);
    sql += "UPDATE user SET email = NULL WHERE username = 'no_address';
            UPDATE user SET disabled_at = '2026-11-01 08:00:00.000000'
            WHERE username = 'disabled';
            UPDATE user SET email = 'suggester@example.com' WHERE username = 'editor';";
    sql += &choose("editor", "email", true);
    // Another kind, and another channel.
    sql += "INSERT INTO notification_choice (user_id, kind, channel, \"on\")
            SELECT id, 'low_stock', 'email', 1 FROM user WHERE username = 'quiet_admin';";
    sql += &choose("quiet_admin", "phone", true);
    shelf.server.sql(&sql).await;

    let body = json!({"product_id": black, "spools": 1});
    done(suggest(&shelf, &shelf.editor, body).await);
    mail.wait_for::<2>().await;
    // Deciding tells nobody, nor does a suggestion that is refused.
    done(decide(&shelf, 1, "dismiss").await);
    let refused = json!({"product_id": 99, "spools": 1});
    let answer = suggest(&shelf, &shelf.editor, refused).await;
    assert_eq!(answer.status, 404);
    a_moment().await;

    let to: Vec<String> = mail.emails().into_iter().flat_map(|it| it.to).collect();
    assert_eq!(to, ["zoe@example.com", "eddie@example.com"]);
}

/// The suggestion is made all the same.
#[tokio::test]
async fn a_mail_server_that_is_off_or_refuses_stops_nothing() {
    let mail = FakeMail::start();
    mail.refuse(Refuse::Email, 100);
    for settings in [Vec::new(), mail.settings()] {
        let shelf = Shelf::on(Server::start_with(&settings)).await;
        shelf
            .server
            .sql(&people(&[("boss", "admin", Some(true))]))
            .await;
        let black = shelf.product_made("Black", "PLA", "000000FF").await;

        let body = json!({"product_id": black, "spools": 1});
        let list = done(suggest(&shelf, &shelf.editor, body).await);

        assert_eq!(list["suggestions"].as_array().unwrap().len(), 1);
        if !settings.is_empty() {
            // The server ends with this turn of the loop, and what it hasn't sent is lost.
            support::waiting::wait_until("an attempt", || mail.attempts() > 0).await;
        }
    }
}

/// On by default there, by Web Push and by FCM. It has what the email has, and the page's path.
#[tokio::test]
async fn an_editor_s_phones_are_notified() {
    let push = FakePush::start();
    let account = ServiceAccount::new();
    let settings = [push.settings(), account.settings()].concat();
    let shelf = Shelf::on(Server::start_with(&settings)).await;
    let server = &shelf.server;
    let sql = people(&[
        ("eddie", "editor", None),
        ("boss", "admin", None),
        ("off", "admin", None),
        ("disabled", "editor", None),
        ("viewer", "viewer", None),
    ]) + &choose("off", "phone", false)
        + "UPDATE user SET disabled_at = '2026-11-01 08:00:00.000000'
           WHERE username = 'disabled';";
    server.sql(&sql).await;
    let phone = |id: &str| WebPushPhone::new(id, &push);
    let (first, second) = (phone("a-pixel"), phone("b-pixel"));
    second.register(server, "eddie").await;
    first.register(server, "eddie").await;
    let fcm = FcmPhone::new("galaxy");
    fcm.register(server, "boss").await;
    // Its token was revoked, or its owner isn't told.
    for (id, owner) in [
        ("c-revoked", "eddie"),
        ("d-off", "off"),
        ("e-disabled", "disabled"),
        ("f-viewer", "viewer"),
        ("g-suggester", "editor"),
    ] {
        phone(id).register(server, owner).await;
    }
    let revoke = "UPDATE device SET revoked_at = '2026-11-01 08:00:00.000000'
                  WHERE id = 'c-revoked'";
    server.sql(revoke).await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;

    let body = json!({"product_id": black, "spools": 1});
    done(suggest(&shelf, &shelf.editor, body).await);

    push.wait_for::<3>().await;
    a_moment().await;
    let messages = push.messages();
    assert_eq!(messages.len(), 3);
    let to = |phone: &WebPushPhone| {
        let endpoint = phone.endpoint();
        let mut messages = messages.iter();
        messages
            .find(|message| endpoint.ends_with(&message.path))
            .unwrap()
    };
    let payload = first.decrypt(to(&first)).to_string();
    assert_snapshot!(payload);
    assert_eq!(second.decrypt(to(&second)).to_string(), payload);
    let by_fcm = messages
        .iter()
        .find(|message| message.path.starts_with("/v1/projects/"));
    let by_fcm: Value = serde_json::from_slice(&by_fcm.unwrap().body).unwrap();
    assert_eq!(by_fcm["message"]["token"], json!(fcm.token));
    assert_eq!(by_fcm["message"]["data"].to_string(), payload);
}
