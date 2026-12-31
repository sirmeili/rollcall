//! Changing what a print request holds by hand: a filament's grams, and holds on spools.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::Answer;
use support::requests::{APPROVED, Desk, QUEUED, STATUSES, SUBMITTED, WAITING, with};
use support::shelf::{done, refused, told};

/// Request 1 waits for filament: its choice 1 has 1300 g of 1500 g of black, on spool 1 (hold 1)
/// and spool 2 (hold 2).
async fn waiting() -> Desk {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.approved(id, &[1500]).await;
    assert_eq!(desk.holds().await, "1: 1 300 g, 1: 2 1000 g");
    desk
}

fn in_waiting(fields: Value) -> Value {
    with(json!({ "from_status": WAITING }), fields)
}

impl Change<'_> {
    async fn by(&self, session: &str) -> Answer {
        let Self(desk, method, path, body) = self;
        desk.ask(session, method.clone(), path, body).await
    }
}

struct Change<'a>(&'a Desk, Method, &'a str, Value);

/// The status, whether each filament has all it needs, and the newest history entry.
fn after(answer: Answer) -> String {
    let request = done(answer);
    let choices = request["choices"].as_array().unwrap();
    let choices = choices.iter().map(|choice| {
        let (grams, short) = (&choice["grams"], &choice["short_g"]);
        format!(
            "{grams} g, short {short}, available {}",
            choice["available_g"]
        )
    });
    let newest = request["history"].as_array().unwrap().iter().take(2);
    let newest = newest.map(|entry| {
        let who = [&entry["username"], &entry["token_name"]];
        let who = who.iter().find_map(|name| name.as_str()).unwrap_or("-");
        format!("{} by {who}", entry["kind"].as_str().unwrap())
    });
    format!(
        "{}; {}; {}",
        request["status"].as_str().unwrap(),
        choices.collect::<Vec<_>>().join("; "),
        newest.collect::<Vec<_>>().join(", ")
    )
}

/// The holds are let go and placed again.
#[tokio::test]
async fn a_filament_gets_new_grams() {
    let desk = waiting().await;
    let mut said = String::new();
    for grams in [2000, 1300] {
        let body = in_waiting(json!({ "grams": grams }));
        let change = Change(&desk, Method::PUT, "/1/choices/1/grams", body);
        said += &format!("{grams}: {}\n", after(change.by(&desk.editor).await));
        said += &format!("  {}\n", desk.holds().await);
    }
    // Once covered it is Queued, and stays so when it is short again.
    let body = json!({"from_status": QUEUED, "grams": 1400});
    let change = Change(&desk, Method::PUT, "/1/choices/1/grams", body);
    said += &format!("1400: {}\n", after(change.by(&desk.admin).await));
    assert_snapshot!(said + &desk.stored().await);
}

/// Any product's spool will do, for a color that looks the same.
#[tokio::test]
async fn a_spool_is_held_by_hand() {
    let desk = waiting().await;
    let mut said = String::new();
    for (spool, grams) in [(5, 100), (5, 50), (3, 50)] {
        let body = in_waiting(json!({"spool_id": spool, "grams": grams}));
        let change = Change(&desk, Method::POST, "/1/choices/1/holds", body);
        said += &format!(
            "{spool} {grams}: {}\n",
            after(change.by(&desk.editor).await)
        );
        said += &format!("  {}\n", desk.holds().await);
    }
    // The grams of spool 3 aren't known, so it covers nothing. This is the rest.
    let body = in_waiting(json!({"spool_id": 5, "grams": 50}));
    let change = Change(&desk, Method::POST, "/1/choices/1/holds", body);
    said += &format!("5 50: {}\n", after(change.by(&desk.editor).await));
    assert_snapshot!(said + &desk.stored().await);
}

/// A change that frees filament doesn't take it back at once. The next change of stock does.
#[tokio::test]
async fn a_hold_is_changed_and_removed() {
    let desk = waiting().await;
    let mut said = String::new();
    let mut say = async |what: &str, change: Change<'_>| {
        let answer = change.by(&desk.admin).await;
        said += &format!("{what}: {}\n  {}\n", after(answer), desk.holds().await);
    };

    let body = in_waiting(json!({"spool_id": 2, "grams": 400}));
    say("less", Change(&desk, Method::PUT, "/1/holds/2", body)).await;
    let body = in_waiting(json!({"spool_id": 1, "grams": 200}));
    say(
        "less of the other",
        Change(&desk, Method::PUT, "/1/holds/1", body),
    )
    .await;
    let body = in_waiting(json!({"spool_id": 5, "grams": 500}));
    say(
        "another spool",
        Change(&desk, Method::PUT, "/1/holds/3", body),
    )
    .await;
    let path = "/1/holds/4?from_status=waiting_on_filament";
    say("removed", Change(&desk, Method::DELETE, path, json!({}))).await;
    // More for a spool that is held already is added to that hold.
    let body = in_waiting(json!({"spool_id": 5, "grams": 0}));
    let nothing = Change(&desk, Method::PUT, "/1/holds/5", body);
    let nothing = refused(&nothing.by(&desk.admin).await);

    assert_eq!(nothing.0, 422);
    let holds = desk.holds().await;
    desk.shelf.spool_added(4).await;
    said += &format!("a new spool, of another product: {}\n", desk.holds().await);
    assert_ne!(desk.holds().await, holds);
    assert_snapshot!(said);
}

/// What the change frees goes to another request that waits.
#[tokio::test]
async fn filament_that_a_change_frees_goes_to_another_request() {
    let desk = waiting().await;
    let second = desk.submitted(json!({"title": "Second"})).await;
    desk.approved(second, &[250]).await;

    let path = "/1/holds/1?from_status=waiting_on_filament";
    let change = Change(&desk, Method::DELETE, path, json!({}));
    let first = after(change.by(&desk.admin).await);

    let seen = desk.seen(&desk.admin, second).await;
    assert_eq!(seen["status"], QUEUED);
    assert_snapshot!(format!("{first}\n{}", desk.holds().await));
}

/// Approved and never given grams, or covered already.
#[tokio::test]
async fn a_change_queues_a_request_only_when_it_is_covered() {
    let desk = Desk::new().await;
    let id = desk
        .submitted(json!({"choices": [{"product_id": 1}, {"product_id": 4}]}))
        .await;
    desk.put_in(id, APPROVED).await;
    let set = async |choice: i64, grams: i64| {
        let path = format!("/1/choices/{choice}/grams");
        let body = json!({"from_status": APPROVED, "grams": grams});
        after(
            Change(&desk, Method::PUT, &path, body)
                .by(&desk.admin)
                .await,
        )
    };

    let one = set(1, 100).await;
    let both = set(2, 100).await;

    assert_snapshot!(format!("{one}\n{both}\n{}", desk.holds().await));
}

#[tokio::test]
async fn what_can_t_be_held_is_refused() {
    let desk = waiting().await;
    let other = desk.submitted(json!({"title": "Other"})).await;
    desk.approved(other, &[10]).await;
    desk.sql(
        "INSERT INTO spool_hold (id, spool_id, grams, holder_type, holder_id, created_at,
                                 released_at, release_reason) VALUES
             (90, 1, 5, 'filament_choice', 1, '2026-11-01 08:00:00.000000',
              '2026-11-02 08:00:00.000000', 'changed'),
             (91, 5, 5, 'filament_choice', 2, '2026-11-01 08:00:00.000000', NULL, NULL),
             (92, 5, 5, 'something_else', 1, '2026-11-01 08:00:00.000000', NULL, NULL)",
    )
    .await;
    let before = desk.stored().await;
    let mut said = String::new();
    let hold = |spool: i64, grams: i64| in_waiting(json!({"spool_id": spool, "grams": grams}));
    let grams = |grams: i64| in_waiting(json!({ "grams": grams }));
    let choice = "/1/choices/1/holds";
    for (method, path, body) in [
        (Method::PUT, "/1/choices/1/grams", grams(0)),
        (Method::PUT, "/1/choices/1/grams", grams(100_001)),
        (Method::PUT, "/1/choices/2/grams", grams(0)),
        (Method::POST, choice, hold(5, 0)),
        (Method::POST, choice, hold(99, 0)),
        (Method::POST, choice, hold(99, 5)),
        (Method::POST, choice, hold(4, 5)),
        (Method::POST, choice, hold(5, 491)),
        (Method::POST, choice, hold(1, 1)),
        (Method::POST, "/1/choices/2/holds", hold(99, 0)),
        (Method::PUT, "/1/holds/2", hold(2, 1001)),
        (Method::PUT, "/1/holds/90", hold(5, 0)),
        (Method::PUT, "/1/holds/91", hold(5, 5)),
        (Method::PUT, "/1/holds/92", hold(5, 5)),
        (Method::PUT, "/1/holds/99", hold(5, 5)),
        (
            Method::DELETE,
            "/1/holds/90?from_status=waiting_on_filament",
            json!({}),
        ),
        (
            Method::DELETE,
            "/1/holds/91?from_status=waiting_on_filament",
            json!({}),
        ),
        (Method::DELETE, "/1/holds/1?from_status=queued", json!({})),
    ] {
        let what = format!("{method} {path} {body}");
        let change = Change(&desk, method, path, body);
        said += &told(what, &change.by(&desk.admin).await);
    }
    assert_snapshot!(said);
    assert_eq!(desk.stored().await, before);
}

/// The numbers in these texts have commas.
#[tokio::test]
async fn a_large_spool_says_how_much_it_has() {
    let desk = waiting().await;
    desk.sql("UPDATE spool SET grams_left_g = 1234567 WHERE id = 5")
        .await;
    let body = in_waiting(json!({"spool_id": 5, "grams": 100_000}));
    done(
        Change(&desk, Method::POST, "/1/choices/1/holds", body)
            .by(&desk.admin)
            .await,
    );
    desk.sql("UPDATE spool SET grams_left_g = 101234 WHERE id = 5")
        .await;
    desk.put_in(1, WAITING).await;

    let body = in_waiting(json!({"spool_id": 5, "grams": 1235}));
    let answer = Change(&desk, Method::POST, "/1/choices/1/holds", body)
        .by(&desk.admin)
        .await;

    let why = r#"{"problems":{"grams":"This spool has about 1,234 g available."}}"#;
    assert_eq!(refused(&answer), (422, why.to_owned()));
}

/// In which statuses, for an Admin, an Editor and their tokens.
#[tokio::test]
async fn holds_change_only_before_printing() {
    let desk = waiting().await;
    let server = &desk.shelf.server;
    let tokens = [
        server.machine_token("admin").await,
        server.machine_token("editor").await,
    ];
    let mut said = String::new();
    for status in STATUSES {
        let body = json!({"from_status": status, "grams": 1500});
        let path = "/1/choices/1/grams";
        let mut answers = Vec::new();
        for session in [&desk.admin, &desk.editor] {
            desk.put_in(1, status).await;
            answers.push(
                Change(&desk, Method::PUT, path, body.clone())
                    .by(session)
                    .await,
            );
        }
        for token in &tokens {
            desk.put_in(1, status).await;
            answers.push(desk.ask_with_token(token, Method::PUT, path, &body).await);
        }
        said += &format!("{status}\n");
        for answer in answers {
            said += &match answer.status {
                200 => format!("  {}\n", after(answer)),
                _ => format!("  {:?}\n", refused(&answer)),
            };
        }
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_body_that_isn_t_right_is_told_as_fastapi_does() {
    let desk = Desk::new().await;
    desk.submitted(json!({})).await;
    let mut said = String::new();
    for (method, path, body) in [
        (Method::PUT, "/x/choices/y/grams", json!({})),
        (
            Method::PUT,
            "/1/choices/1/grams",
            json!({"from_status": "x", "grams": "x", "a": 1}),
        ),
        (Method::POST, "/x/choices/y/holds", json!({})),
        (
            Method::POST,
            "/1/choices/1/holds",
            json!({"from_status": SUBMITTED, "spool_id": null, "grams": 1.5}),
        ),
        (Method::PUT, "/x/holds/y", json!([])),
        (Method::DELETE, "/x/holds/y", json!({})),
        (Method::DELETE, "/1/holds/1?from_status=x", json!({})),
        (Method::DELETE, "/1/holds/1?from_status=", json!({})),
    ] {
        let what = format!("{method} {path} {body}");
        said += &told(
            what,
            &Change(&desk, method, path, body).by(&desk.admin).await,
        );
    }
    assert_snapshot!(said);
}
