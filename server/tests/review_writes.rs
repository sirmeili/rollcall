//! `POST /review/…`: resolving what waits in Review, and bringing it back.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::send;
use support::program::ADMIN_TOKEN;
use support::shelf::{REVIEW, SPOOLS, Shelf, done, refused, same_tag, told};

/// A shelf with a spool that was first scanned as empty, which is flagged, and that event's ID.
async fn with_flagged() -> (Shelf, String) {
    let shelf = Shelf::new().await;
    let at = json!({"scanned_at": "2026-11-01T09:00:00Z"});
    let scan = shelf.scan_with(&same_tag(1, "000000FF"), "empty", at).await;
    let id = scan["event_id"].as_str().unwrap().to_owned();
    (shelf, id)
}

fn event(id: &str, action: &str) -> String {
    format!("{REVIEW}/events/{id}/{action}")
}

const WHO: &str = "SELECT group_concat(coalesce(reviewed_at > '2026-12', '-') || ' '
                          || coalesce(reviewed_by, '-') || ' '
                          || coalesce(reviewed_by_token_id, '-'), '; ') FROM event";

// --- Flagged events ----------------------------------------------------------------------------

#[tokio::test]
async fn a_flagged_event_is_accepted_and_brought_back() {
    let (shelf, id) = with_flagged().await;
    let token = shelf.server.machine_token("editor").await;
    assert_eq!(shelf.review("flagged_events").await.len(), 1);
    let mut said = String::new();

    let accepted = shelf.post(&event(&id, "accept"), json!({})).await;
    said += &told("accept", &accepted);
    said += &format!("{}\n\n", shelf.server.value(WHO).await.unwrap());
    assert_eq!(shelf.review("flagged_events").await.len(), 0);

    // The first review stays.
    let first = shelf.stored(&["event"]).await;
    let request = shelf.server.request(Method::POST, &event(&id, "accept"));
    done(send(request.bearer_auth(&token)).await);
    assert_eq!(shelf.stored(&["event"]).await, first);

    for _ in 0..2 {
        let back = shelf.post(&event(&id, "unaccept"), json!({})).await;
        said += &told("unaccept", &back);
        assert_eq!(shelf.review("flagged_events").await.len(), 1);
    }
    for (who, token) in [("a token", token.as_str()), ("ADMIN_TOKEN", ADMIN_TOKEN)] {
        let request = shelf.server.request(Method::POST, &event(&id, "accept"));
        said += &told(who, &send(request.bearer_auth(token)).await);
        said += &format!("{}\n\n", shelf.server.value(WHO).await.unwrap());
        done(shelf.post(&event(&id, "unaccept"), json!({})).await);
    }

    assert_snapshot!(said);
}

#[tokio::test]
async fn only_flagged_events_in_effect_are_accepted_or_brought_back() {
    let (shelf, flagged) = with_flagged().await;
    let right = shelf.scan(&same_tag(2, "000000FF"), "received").await;
    let right = right["event_id"].as_str().unwrap();
    done(shelf.undo(&json!(flagged)).await);
    let unknown = "20000000-0000-4000-8000-0000000fffff";
    let mut said = String::new();

    for action in ["accept", "unaccept", "accept-as-new"] {
        for (what, id) in [
            ("not flagged", right),
            ("undone", flagged.as_str()),
            ("unknown", unknown),
            ("not an ID", "one"),
        ] {
            let answer = shelf.post(&event(id, action), json!({})).await;
            said += &told(format!("{action} {what}"), &answer);
        }
    }

    assert_snapshot!(said);
}

// --- Accept as new -----------------------------------------------------------------------------

/// SQL for a spool that the AMS saw first, with this many percent left, or none known.
fn seen_by_ams(id: u8, percent: &str) -> String {
    let left = if percent == "NULL" { "NULL" } else { "400" };
    format!(
        "INSERT INTO product (id, material_id, filament_type, color_rgba, display_name,
                              low_stock_threshold, provisional, from_ams, created_at)
         VALUES ({id}, 'GFA00', 'PLA', '0{id}0000FF', 'Roll {id}', 0, 1, 1,
                 '2026-11-01 08:00:00.000000');
         INSERT INTO spool (id, tray_uid, product_id, state, received_at, opened_at,
                            remaining_pct, net_weight_g, grams_left_g, arrival_counted, created_at)
         VALUES ({id}, '0{id}', {id}, 'open', '2026-11-01 08:00:00.000000',
                 '2026-11-01 08:00:00.000000', {percent}, 755, {left}, 1,
                 '2026-11-01 08:00:00.000000');
         INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged,
                            payload_json)
         VALUES ('4000000000004000800000000000000{id}', {id}, 'opened', 'ams',
                 '2026-11-01 08:00:00.000000', '2026-11-01 08:00:00.000000', 1, 'null')"
    )
}

fn as_new(id: u8) -> String {
    event(
        &format!("40000000-0000-4000-8000-00000000000{id}"),
        "accept-as-new",
    )
}

#[tokio::test]
async fn a_spool_the_ams_saw_first_is_accepted_as_new() {
    let shelf = Shelf::new().await;
    let mut said = String::new();
    for (id, percent, body) in [
        // 755 g × 50 % is 377.5 g, and 755 g × 30 % is 226.5 g: to the even number.
        (1, "50", json!({})),
        (2, "30", json!({"spool_price_minor": 1999})),
        // Without a figure, a received spool is full.
        (3, "NULL", json!({"spool_price_minor": null})),
        (4, "0", json!({"spool_price_minor": 0})),
    ] {
        shelf.server.sql(&seen_by_ams(id, percent)).await;
        let answer = shelf.post(&as_new(id), body.clone()).await;
        said += &told(&body, &answer);
    }

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&["spool", "event"]).await);
    assert_eq!(shelf.review("flagged_events").await.len(), 0);
    // It is not the first action of the spool now.
    let again = shelf.post(&as_new(1), json!({})).await;
    let detail = "only an AMS Opened on a spool the AMS saw first can be accepted as new";
    assert_eq!(refused(&again), (409, detail.to_owned()));
}

/// The spool is then as Accept would have left it.
#[tokio::test]
async fn undoing_an_accept_as_new_undoes_only_the_received() {
    let shelf = Shelf::new().await;
    shelf.server.sql(&seen_by_ams(1, "40")).await;
    let received = done(shelf.post(&as_new(1), json!({})).await);

    done(shelf.undo(&received["id"]).await);

    let spool = shelf.spool(1).await;
    assert_eq!(spool["state"], "open");
    assert_eq!(spool["received_at"], "2026-11-01T08:00:00Z");
    assert_eq!(shelf.review("flagged_events").await.len(), 0);
}

/// It arrived when the AMS saw it, and so not again.
#[tokio::test]
async fn a_spool_accepted_as_new_does_not_arrive_twice() {
    let shelf = Shelf::new().await;
    shelf.server.sql(&seen_by_ams(1, "40")).await;
    let ordered = "/api/v1/shopping-list/items/1/ordered";
    done(shelf.post(ordered, json!({"spools": 2})).await);

    done(shelf.post(&as_new(1), json!({})).await);

    assert_eq!(shelf.product(1).await["on_order"], 2);
}

#[tokio::test]
async fn an_accept_as_new_that_is_wrong_changes_nothing() {
    let shelf = Shelf::new().await;
    shelf.server.sql(&seen_by_ams(1, "40")).await;
    let before = shelf.stored(&["spool", "event"]).await;
    let token = shelf.server.machine_token("editor").await;
    let mut said = String::new();

    for body in [
        json!({"spool_price_minor": -1}),
        json!({"spool_price_minor": "5"}),
        json!({"price": 5}),
        json!([]),
    ] {
        said += &told(&body, &shelf.post(&as_new(1), body.clone()).await);
    }
    let request = shelf.server.request(Method::POST, &as_new(1));
    said += &told("no body", &send(request.bearer_auth(token)).await);

    assert_snapshot!(said);
    assert_eq!(shelf.stored(&["spool", "event"]).await, before);
}

// --- Unidentified tags -------------------------------------------------------------------------

#[tokio::test]
async fn an_unidentified_tag_is_dismissed_and_brought_back() {
    let shelf = Shelf::new().await;
    let unread = json!({"read_ok": false, "blocks": []});
    shelf
        .scan_with(&same_tag(1, "000000FF"), "received", unread)
        .await;
    shelf.scan(&same_tag(2, "000000FF"), "received").await;
    let dismissed = "SELECT dismissed_at > '2026-12' FROM tag WHERE id = 1";
    let mut said = String::new();

    // Its UID is read in either case, and trimmed.
    let first = shelf
        .post(&format!("{REVIEW}/tags/%20a0b1c201%20/dismiss"), json!({}))
        .await;
    said += &told("dismiss", &first);
    assert_eq!(shelf.server.value(dismissed).await.unwrap(), "1");
    assert_eq!(shelf.review("unidentified_tags").await.len(), 0);
    shelf
        .server
        .sql("UPDATE tag SET dismissed_at = '2027-01-01 00:00:00.000000' WHERE id = 1")
        .await;
    done(
        shelf
            .post(&format!("{REVIEW}/tags/A0B1C201/dismiss"), json!({}))
            .await,
    );
    let first = "SELECT dismissed_at FROM tag WHERE id = 1";
    let first = shelf.server.value(first).await.unwrap();
    assert_eq!(first, "2027-01-01 00:00:00.000000");
    for _ in 0..2 {
        let back = shelf
            .post(&format!("{REVIEW}/tags/A0B1C201/restore"), json!({}))
            .await;
        said += &told("restore", &back);
        assert_eq!(shelf.review("unidentified_tags").await.len(), 1);
    }
    for action in ["dismiss", "restore"] {
        for uid in ["A0B1C202", "FFFFFFFF", "%C3%A9"] {
            let path = format!("{REVIEW}/tags/{uid}/{action}");
            said += &told(&path, &shelf.post(&path, json!({})).await);
        }
    }

    assert_snapshot!(said);
}

// --- Likely empty ------------------------------------------------------------------------------

#[tokio::test]
async fn a_likely_empty_spool_is_dismissed_and_brought_back() {
    let shelf = Shelf::new().await;
    for (id, percent) in [(1, "0"), (2, "1"), (3, "NULL")] {
        shelf.server.sql(&seen_by_ams(id, percent)).await;
    }
    let sealed = shelf.scan(&same_tag(1, "000000FF"), "received").await;
    let sealed = sealed["spool"]["id"].to_string();
    shelf
        .server
        .sql(&format!(
            "UPDATE spool SET remaining_pct = 0 WHERE id = {sealed}"
        ))
        .await;
    let mut said = String::new();

    for (id, action) in [
        ("1", "restore"),
        ("1", "dismiss"),
        ("1", "dismiss"),
        ("1", "restore"),
        ("1", "restore"),
        ("2", "dismiss"),
        ("3", "dismiss"),
        (&sealed, "dismiss"),
        ("99", "dismiss"),
        ("99", "restore"),
        ("x", "dismiss"),
        ("x", "restore"),
    ] {
        let path = format!("{REVIEW}/spools/{id}/{action}");
        let answer = shelf.post(&path, json!({})).await;
        said += &told(&path, &answer);
        said += &format!("{} in Review\n\n", shelf.review("likely_empty").await.len());
    }

    assert_snapshot!(said);
}

/// The spool that was dismissed isn't open any more, and dismissing it again is harmless.
#[tokio::test]
async fn a_dismissed_spool_can_be_dismissed_whatever_it_is_now() {
    let shelf = Shelf::new().await;
    shelf.server.sql(&seen_by_ams(1, "0")).await;
    let path = format!("{REVIEW}/spools/1/dismiss");
    done(shelf.post(&path, json!({})).await);
    done(
        shelf
            .post(&format!("{SPOOLS}/1/events"), json!({"action": "empty"}))
            .await,
    );

    assert_eq!(done(shelf.post(&path, json!({})).await), Value::Null);
}
