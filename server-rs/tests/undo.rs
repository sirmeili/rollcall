//! `POST /events/{id}/revert`: undoing an event.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send, send_together};
use support::callers::{WRITES, cookie};
use support::program::ADMIN_TOKEN;
use support::shelf::{SPOOLS, Shelf, done, refused, same_tag, undo_path};

/// A shelf with a spool received on the 1st and opened on the 2nd, and the IDs of both events.
async fn with_open_spool() -> (Shelf, [Value; 2]) {
    let shelf = Shelf::new().await;
    let tag = same_tag(1, "000000FF");
    let received = json!({"scanned_at": "2026-11-01T09:00:00Z"});
    let received = shelf.scan_with(&tag, "received", received).await;
    let opened = json!({"scanned_at": "2026-11-02T09:00:00Z"});
    let opened = shelf.scan_with(&tag, "opened", opened).await;
    let events = [received, opened].map(|scan| scan["event_id"].clone());
    (shelf, events)
}

async fn undo_with(shelf: &Shelf, token: &str, event: &Value) -> Answer {
    let request = shelf.server.request(Method::POST, &undo_path(event));
    send(request.bearer_auth(token)).await
}

#[tokio::test]
async fn an_undo_makes_the_spool_what_it_was() {
    let (shelf, [received, opened]) = with_open_spool().await;

    let undone = undo_with(&shelf, &shelf.scanner, &opened).await;

    assert_eq!(undone.status, 200);
    let mut answer = undone.json();
    assert_eq!(answer["reverted_event_id"], opened);
    answer["revert_event_id"] = json!("<id>");
    assert_json_snapshot!(answer);

    // Also when it isn't the last: nothing is left of the spool's life.
    let by_hand = done(shelf.undo(&received).await);
    assert_eq!(by_hand["spool"]["state"], "unknown");
    assert_snapshot!(shelf.stored(&["spool", "event"]).await);
}

/// It is written down who did it, in the way that they did it.
#[tokio::test]
async fn an_undo_records_who_did_it() {
    let (shelf, _) = with_open_spool().await;
    let phone = shelf.add_device("pixel", Some("editor")).await;
    let machine = shelf.server.machine_token("editor").await;
    let events = format!("{SPOOLS}/1/events");
    let mut undone = Vec::new();
    for _ in 0..3 {
        let made = shelf.post(&events, json!({"action": "opened"})).await;
        undone.push(done(made)["event"]["id"].clone());
    }
    let tag = same_tag(1, "000000FF");
    let body = support::shelf::scan_body(&tag, "opened", json!({"device_id": "pixel"}));
    let scanned = shelf.post_scan(&phone, &body).await.json();

    done(shelf.undo(&undone[0]).await);
    done(undo_with(&shelf, &machine, &undone[1]).await);
    done(undo_with(&shelf, ADMIN_TOKEN, &undone[2]).await);
    done(undo_with(&shelf, &phone, &scanned["event_id"]).await);

    let who = "SELECT group_concat(source || ' ' || coalesce(device_id, '-') || ' '
                      || coalesce(user_id, '-') || ' ' || coalesce(machine_token_id, '-'), '; ')
               FROM (SELECT * FROM event WHERE type = 'revert' ORDER BY recorded_at)";
    assert_snapshot!(shelf.server.value(who).await.unwrap());
}

#[tokio::test]
async fn an_undo_that_can_t_be_is_refused() {
    let (shelf, [_, opened]) = with_open_spool().await;
    let other = shelf.add_device("scanner-2", None).await;
    let before = shelf.stored(&["spool", "event"]).await;

    let theirs = undo_with(&shelf, &other, &opened).await;
    let detail = "a scanner can only undo its own events".to_owned();
    assert_eq!(refused(&theirs), (403, detail));
    let unknown = json!("20000000-0000-4000-8000-0000000fffff");
    for token in [&other, ADMIN_TOKEN] {
        let unknown = undo_with(&shelf, token, &unknown).await;
        assert_eq!(refused(&unknown), (404, "no such event".to_owned()));
    }
    let broken = undo_with(&shelf, &other, &json!("one")).await;
    assert_snapshot!(broken.text);
    assert_eq!(broken.status, 422);
    assert_eq!(shelf.stored(&["spool", "event"]).await, before);

    let undo = done(shelf.undo(&opened).await);
    let twice = shelf.undo(&opened).await;
    let detail = "the event has already been undone".to_owned();
    assert_eq!(refused(&twice), (409, detail));
    let undone = shelf.undo(&undo["revert_event_id"]).await;
    let detail = "an undo cannot itself be undone".to_owned();
    assert_eq!(refused(&undone), (409, detail));
}

/// An ID can be written with or without dashes, in either case.
#[tokio::test]
async fn an_event_s_id_is_read_as_a_scan_s_is() {
    let (shelf, [received, opened]) = with_open_spool().await;
    let plain = opened.as_str().unwrap().replace('-', "").to_uppercase();
    let braces = format!("%7B{}%7D", received.as_str().unwrap());

    for id in [plain, braces] {
        assert_eq!(shelf.undo(&json!(id)).await.status, 200, "{id}");
    }
}

#[tokio::test]
async fn an_undo_needs_an_editor_or_a_scanner() {
    let (shelf, [_, opened]) = with_open_spool().await;
    let viewer = shelf.server.session("viewer").await;
    let token = shelf.server.machine_token("viewer").await;
    let path = undo_path(&opened);
    let request = || shelf.server.request(Method::POST, &path);

    let viewer = send(shelf.server.write(Method::POST, &path, &viewer)).await;
    let token = undo_with(&shelf, &token, &opened).await;
    let nobody = send(request()).await;
    // The browser's own request, but not from the web app.
    let without_header = send(request().header("Cookie", cookie(&shelf.editor))).await;
    let with_a_bad_token = request()
        .header("Cookie", cookie(&shelf.editor))
        .header(WRITES.0, WRITES.1);
    let with_a_bad_token = send(with_a_bad_token.bearer_auth("rcd_unknown")).await;

    let said: Vec<String> = [&viewer, &token, &nobody, &without_header, &with_a_bad_token]
        .map(|answer| format!("{} {}", answer.status, answer.text))
        .to_vec();
    assert_snapshot!(said.join("\n"));
    assert_eq!(shelf.server.count("SELECT count(*) FROM event").await, 2);
}

/// What the scan's spool was is what the event's own answer says, also after the undo.
#[tokio::test]
async fn a_scan_sent_again_after_its_undo_gets_its_answer() {
    let shelf = Shelf::new().await;
    let tag = same_tag(1, "000000FF");
    let body = support::shelf::scan_body(&tag, "received", json!({}));
    let first = shelf.post_scan(&shelf.scanner, &body).await;
    done(shelf.undo(&body["event_id"]).await);

    let again = shelf.post_scan(&shelf.scanner, &body).await;

    assert_eq!((again.status, again.text), (200, first.text));
    assert_eq!(shelf.spool(1).await["state"], "unknown");
    let lookup = shelf.scan(&tag, "lookup").await;
    assert_eq!(
        (&lookup["state"], &lookup["suggested"]),
        (&json!("unknown"), &json!("received"))
    );
}

/// Two people can press Undo together.
#[tokio::test]
async fn an_event_is_undone_once() {
    let (shelf, [_, opened]) = with_open_spool().await;
    let undo = || {
        let request = shelf.server.request(Method::POST, &undo_path(&opened));
        request.bearer_auth(ADMIN_TOKEN)
    };

    let mut statuses = send_together((0..6).map(|_| undo())).await;

    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409, 409, 409, 409, 409]);
    let undos = "SELECT count(*) FROM event WHERE type = 'revert'";
    assert_eq!(shelf.server.count(undos).await, 1);
}
