//! `GET /api/v1/events`, every event, and `/review`, what needs a person's attention.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::server::Server;

const EVENTS: &str = "/api/v1/events";
const REVIEW: &str = "/api/v1/review";

/// A server with the data in seeds/stock.sql and seeds/lookups.sql, and a token to read it with.
struct Activity {
    server: Server,
    viewer: String,
}

impl Activity {
    async fn new() -> Self {
        let server = Server::start();
        server.sql(include_str!("seeds/stock.sql")).await;
        server.sql(include_str!("seeds/lookups.sql")).await;
        let viewer = server.machine_token("viewer").await;
        Self { server, viewer }
    }

    async fn get(&self, path: &str) -> Answer {
        send(self.server.get(path).bearer_auth(&self.viewer)).await
    }

    async fn events(&self, query: &str) -> Value {
        let answer = self.get(&format!("{EVENTS}{query}")).await;
        assert_eq!(answer.status, 200, "{query}: {}", answer.text);
        answer.json()
    }

    async fn review(&self) -> Value {
        let answer = self.get(REVIEW).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        answer.json()
    }

    /// Change something, as an Editor.
    async fn post(&self, path: &str) -> Answer {
        let request = self.server.request(Method::POST, path);
        send(request.bearer_auth("rcm_editor-token")).await
    }
}

/// An ID in seeds/lookups.sql, by its last digit.
fn event(digit: char) -> String {
    format!("10000000-0000-4000-8000-00000000000{digit}")
}

/// The last digit of each event's ID, in order.
fn digits(events: &Value) -> String {
    let ids = events.as_array().unwrap().iter().map(|event| &event["id"]);
    ids.map(|id| id.as_str().unwrap().chars().last().unwrap())
        .collect()
}

fn ids(items: &Value) -> Vec<i64> {
    let items = items.as_array().unwrap().iter();
    items.map(|item| item["id"].as_i64().unwrap()).collect()
}

// --- Events ------------------------------------------------------------------------------------

#[tokio::test]
async fn events_are_shown_with_who_made_undid_and_reviewed_them() {
    let activity = Activity::new().await;

    assert_json_snapshot!(activity.events("").await);
}

#[tokio::test]
async fn an_event_is_written_as_compact_json() {
    let activity = Activity::new().await;

    let one = activity.get(&format!("{EVENTS}?limit=1&offset=7")).await;

    assert_snapshot!(one.summary());
}

#[tokio::test]
async fn events_are_found_by_spool_and_source_a_page_at_a_time() {
    let activity = Activity::new().await;

    // Newest first. The last two were recorded at the same moment, and go by ID.
    for (query, found, page) in [
        ("", "6dcba94873512", [13, 50, 0]),
        ("?spool_id=2", "432", [3, 50, 0]),
        ("?spool_id=99", "", [0, 50, 0]),
        ("?source=ui", "c73", [3, 50, 0]),
        ("?source=ams", "d9", [2, 50, 0]),
        ("?source=machine_token", "85", [2, 50, 0]),
        ("?source=scanner&spool_id=2", "42", [2, 50, 0]),
        ("?limit=2", "6d", [13, 2, 0]),
        ("?limit=200&offset=11", "12", [13, 200, 11]),
        ("?offset=13", "", [13, 50, 13]),
        ("?source=scanner&limit=1&offset=1", "b", [6, 1, 1]),
    ] {
        let events = activity.events(query).await;
        let shown = json!([events["total"], events["limit"], events["offset"]]);
        assert_eq!(shown, json!(page), "{query}");
        assert_eq!(digits(&events["items"]), found, "{query}");
    }
}

#[tokio::test]
async fn events_say_what_is_wrong_with_each_value() {
    let activity = Activity::new().await;
    let mut answers = Vec::new();

    for query in [
        "?source=fax",
        "?source=",
        "?limit=0",
        "?limit=201",
        "?offset=-1",
        "?offset=x&limit=x&source=UI&spool_id=1.5",
    ] {
        let answer = activity.get(&format!("{EVENTS}{query}")).await;
        assert_eq!(answer.status, 422, "{query}");
        answers.push(json!({ "query": query, "answer": answer.json() }));
    }

    assert_json_snapshot!(answers);
}

/// Accept as new is for the AMS's flagged Opened, while it is the spool's first event in effect.
#[tokio::test]
async fn accept_as_new_is_offered_only_for_the_spool_s_first_event() {
    let activity = Activity::new().await;
    let opened = "id = '10000000000040008000000000000009'";
    // Another event of the same spool.
    let other = |occurred: &str, recorded: &str| {
        format!(
            "INSERT OR REPLACE INTO event
                 (id, spool_id, type, source, occurred_at, recorded_at, flagged)
             VALUES ('20000000000040008000000000000001', 5, 'received', 'ui', '{occurred}',
                     '{recorded}', 0)"
        )
    };
    let earlier = "2026-11-04 08:59:59.000000";
    let same = "2026-11-04 09:00:00.000000";
    let later = "2026-11-04 09:00:01.000000";

    for (change, offered) in [
        // It happened later, though it was recorded first.
        (other(later, earlier), true),
        // At the same moment, and recorded later.
        (other(same, later), true),
        // At the same moment, and recorded before.
        (other(same, earlier), false),
        (other(earlier, later), false),
        // Undone, it doesn't count.
        (
            "UPDATE event SET reverted_by = '10000000000040008000000000000008'
             WHERE spool_id = 5 AND source = 'ui'"
                .to_owned(),
            true,
        ),
        // Accepting it changes nothing. An undo, or a scan, does.
        (
            format!("UPDATE event SET reviewed_at = '{later}' WHERE {opened}"),
            true,
        ),
        (
            format!("UPDATE event SET source = 'scanner' WHERE {opened}"),
            false,
        ),
        (
            format!(
                "UPDATE event SET source = 'ams',
                     reverted_by = '10000000000040008000000000000008' WHERE {opened}"
            ),
            false,
        ),
        (
            format!("UPDATE event SET reverted_by = NULL, flagged = 0 WHERE {opened}"),
            false,
        ),
        (
            format!("UPDATE event SET flagged = 1, type = 'empty' WHERE {opened}"),
            false,
        ),
    ] {
        activity.server.sql(&change).await;
        let events = activity.events("?spool_id=5").await;
        let items = events["items"].as_array().unwrap();
        let shown = items.iter().find(|item| item["id"] == event('9')).unwrap();
        assert_eq!(shown["can_accept_as_new"], offered, "{change}");
    }
}

// --- Review ------------------------------------------------------------------------------------

#[tokio::test]
async fn review_lists_what_needs_a_person() {
    let activity = Activity::new().await;
    // Two spools the AMS says are empty. The one opened first comes first.
    let empty = "UPDATE spool SET remaining_pct = 0 WHERE state = 'open'";
    activity.server.sql(empty).await;

    assert_json_snapshot!(activity.review().await);
}

#[tokio::test]
async fn review_is_empty_without_anything_to_review() {
    let server = Server::start();
    let viewer = server.machine_token("viewer").await;

    let answer = send(server.get(REVIEW).bearer_auth(viewer)).await;

    assert_snapshot!(answer.summary());
}

#[tokio::test]
async fn a_spool_is_likely_empty_while_open_at_0_percent_and_not_dismissed() {
    let activity = Activity::new().await;

    for (change, likely) in [
        ("UPDATE spool SET remaining_pct = 1 WHERE id = 5", vec![]),
        ("UPDATE spool SET remaining_pct = 0 WHERE id = 5", vec![5]),
        // Open since an unknown time, which counts as the oldest.
        (
            "UPDATE spool SET state = 'open', remaining_pct = 0 WHERE id = 7",
            vec![7, 5],
        ),
        (
            "UPDATE spool SET likely_empty_dismissed_at = '2026-11-05 09:00:00.000000'
             WHERE id = 5",
            vec![7],
        ),
        ("UPDATE spool SET state = 'empty' WHERE id = 7", vec![]),
        ("UPDATE spool SET remaining_pct = NULL", vec![]),
    ] {
        activity.server.sql(change).await;
        assert_eq!(
            ids(&activity.review().await["likely_empty"]),
            likely,
            "{change}"
        );
    }
}

/// Resolving is the Python server's. What it changes is read at once.
#[tokio::test]
async fn what_is_resolved_leaves_review_and_what_is_brought_back_returns() {
    let activity = Activity::new().await;
    activity.server.machine_token("editor").await;
    let shown = async || {
        let review = activity.review().await;
        let tags = review["unidentified_tags"].as_array().unwrap();
        let tags: String = tags
            .iter()
            .map(|tag| &tag["uid"].as_str().unwrap()[..1])
            .collect();
        let duplicates = ids(&review["possible_duplicates"]);
        (digits(&review["flagged_events"]), tags, duplicates)
    };
    let all = ("d94".to_owned(), "DEC".to_owned(), vec![4, 3, 1]);
    assert_eq!(shown().await, all);

    for (resolve, bring_back) in [
        (
            format!("{REVIEW}/events/{}/accept", event('4')),
            format!("{REVIEW}/events/{}/unaccept", event('4')),
        ),
        (
            format!("{REVIEW}/tags/DDDDDDDD/dismiss"),
            format!("{REVIEW}/tags/DDDDDDDD/restore"),
        ),
        (
            format!("{REVIEW}/duplicates/3/keep-separate"),
            format!("{REVIEW}/duplicates/3/restore"),
        ),
    ] {
        let resolved = activity.post(&resolve).await;
        assert!(resolved.status < 300, "{resolve}: {}", resolved.text);
        assert_ne!(shown().await, all, "{resolve}");
        let back = activity.post(&bring_back).await;
        assert!(back.status < 300, "{bring_back}: {}", back.text);
        assert_eq!(shown().await, all, "{bring_back}");
    }

    // An event that is undone needs no review, and neither does the undo.
    let undone = activity
        .post(&format!("{EVENTS}/{}/revert", event('9')))
        .await;
    assert_eq!(undone.status, 200, "{}", undone.text);
    assert_eq!(shown().await.0, "d4");
    let events = activity.events("?spool_id=5").await;
    assert_eq!(events["items"][0]["type"], "revert");
    assert_eq!(events["items"][0]["reverts"], event('9'));
    assert_eq!(events["items"][0]["token_name"], "rcm_editor-token");
    assert_eq!(events["items"][1]["reverted_by"], events["items"][0]["id"]);
}

// --- Both --------------------------------------------------------------------------------------

#[rstest]
#[case::events(EVENTS)]
#[case::review(REVIEW)]
#[tokio::test]
async fn each_is_for_viewers_and_only_read_with_get(#[case] path: &str) {
    let activity = Activity::new().await;
    activity.server.store_device_token("rcd_scanner").await;

    assert_eq!(send(activity.server.get(path)).await.status, 401);
    let scanner = activity.server.get(path).bearer_auth("rcd_scanner");
    assert_eq!(send(scanner).await.status, 403);
    for method in [Method::HEAD, Method::POST, Method::DELETE] {
        let request = activity.server.request(method.clone(), path);
        let answer = send(request.bearer_auth(&activity.viewer)).await;
        assert_eq!(answer.status, 405, "{method}");
        assert_eq!(answer.header("allow"), Some("GET"), "{method}");
    }
}
