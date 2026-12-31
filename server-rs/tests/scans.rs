//! `POST /api/v1/scans`: what a scanner is told, and what is stored.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use reqwest::header::{CONTENT_TYPE, WWW_AUTHENTICATE};
use rollcall::decoder::{SyntheticTag, to_hex};
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{send, send_together};
use support::callers::cookie;
use support::server::Server;
use support::shelf::{PRODUCTS, SCANS, SPOOLS, Shelf, done, refused, same_tag, scan_body};

const T0: &str = "2026-11-01T09:00:00Z";
const T1: &str = "2026-11-02T09:00:00Z";
/// Every table that a scan can write to.
const TABLES: [&str; 5] = ["product", "spool", "tag", "event", "device"];

fn black() -> SyntheticTag {
    same_tag(1, "000000FF")
}

/// The number of products, spools, tags and events.
async fn counts(server: &Server) -> [i64; 4] {
    let mut counts = [0; 4];
    for (count, table) in counts.iter_mut().zip(["product", "spool", "tag", "event"]) {
        *count = server.count(&format!("SELECT count(*) FROM {table}")).await;
    }
    counts
}

// --- Lookup ------------------------------------------------------------------------------------

#[tokio::test]
async fn a_lookup_of_an_unknown_tag_offers_new_and_writes_nothing() {
    let shelf = Shelf::new().await;

    let result = shelf.scan(&black(), "lookup").await;

    assert_json_snapshot!(result);
    assert_eq!(counts(&shelf.server).await, [0; 4]);
}

/// The menu follows the spool's state.
#[tokio::test]
async fn a_lookup_shows_a_known_spool_s_state_and_menu() {
    let shelf = Shelf::new().await;
    let mut said = Vec::new();

    for action in ["received", "opened", "empty"] {
        shelf
            .scan_with(&black(), action, json!({"scanned_at": T0}))
            .await;
        said.push(shelf.scan(&black(), "lookup").await);
    }

    assert_json_snapshot!(said);
}

// --- Actions -----------------------------------------------------------------------------------

/// Everything that is stored, as it is stored.
#[tokio::test]
async fn received_makes_the_product_the_spool_and_the_tag() {
    let shelf = Shelf::new().await;

    let fields = json!({"scanned_at": T0, "event_id": "20000000-0000-4000-8000-00000000F001"});
    let result = shelf.scan_with(&black(), "received", fields).await;

    assert_json_snapshot!(result);
    assert_snapshot!(shelf.stored(&TABLES).await);
}

#[tokio::test]
async fn a_spool_s_whole_life_is_stored() {
    let shelf = Shelf::new().await;
    let mut said = Vec::new();

    for (action, at) in [
        ("received", "2026-11-01T09:00:00.5Z"),
        ("opened", "2026-11-02T11:30:00+02:30"),
        ("opened", "2026-11-03T09:00:00.000001Z"),
        ("empty", "2026-11-04T09:00:00.1234567Z"),
    ] {
        let fields = json!({"scanned_at": at});
        let result = shelf.scan_with(&black(), action, fields).await;
        said.push(format!(
            "{action}: {} {}",
            result["feedback"], result["spool"]
        ));
    }

    assert_snapshot!(said.join("\n"));
    assert_snapshot!(shelf.stored(&["spool", "event"]).await);
}

#[tokio::test]
async fn a_scan_updates_the_device() {
    let shelf = Shelf::new().await;
    let seen =
        "SELECT coalesce(fw_version, 'none') || ' ' || (last_seen_at > '2026-12') FROM device";

    let version = |version: Value| shelf_version(&shelf, version);
    version(json!("0.2.0")).await;
    assert_eq!(shelf.server.value(seen).await.unwrap(), "0.2.0 1");

    // A scan that doesn't say it leaves what is known.
    for nothing in [json!(null), json!("")] {
        version(nothing).await;
        assert_eq!(shelf.server.value(seen).await.unwrap(), "0.2.0 1");
    }
}

async fn shelf_version(shelf: &Shelf, version: Value) {
    let fields = json!({"fw_version": version});
    shelf.scan_with(&black(), "lookup", fields).await;
}

/// Without a time of its own, it happened when the server got it.
#[tokio::test]
async fn a_scan_s_time_is_the_server_s_unless_it_is_given() {
    let shelf = Shelf::new().await;

    shelf.scan(&black(), "received").await;

    let event = "SELECT occurred_at <= recorded_at AND occurred_at > '2026-12' FROM event";
    assert_eq!(shelf.server.count(event).await, 1);
}

#[rstest]
#[case::implied_received("opened", "ok_created", "open", 0)]
#[case::out_of_order("empty", "flagged", "empty", 1)]
#[tokio::test]
async fn an_action_on_an_unknown_spool_makes_it(
    #[case] action: &str,
    #[case] feedback: &str,
    #[case] state: &str,
    #[case] flagged: i64,
) {
    let shelf = Shelf::new().await;

    let result = shelf.scan(&SyntheticTag::default(), action).await;

    assert_eq!(result["feedback"], feedback);
    assert_eq!(result["state"], state);
    assert_eq!(
        shelf.server.count("SELECT flagged FROM event").await,
        flagged
    );
}

#[rstest]
#[case("received", "received", "already_in_state", "sealed")]
#[case("opened", "opened", "already_in_state", "open")]
#[case("opened", "received", "flagged", "open")]
#[case("received", "empty", "flagged", "empty")]
// By hand it would be a correction.
#[case("empty", "opened", "flagged", "open")]
#[tokio::test]
async fn an_action_that_does_not_fit_is_kept_and_said(
    #[case] first: &str,
    #[case] then: &str,
    #[case] feedback: &str,
    #[case] state: &str,
) {
    let shelf = Shelf::new().await;
    shelf.scan(&black(), first).await;

    let result = shelf.scan(&black(), then).await;

    assert_eq!(result["feedback"], feedback);
    assert_eq!(result["state"], state);
    assert_eq!(counts(&shelf.server).await, [1, 1, 1, 2]);
}

#[tokio::test]
async fn either_tag_of_a_spool_finds_it() {
    let shelf = Shelf::new().await;
    let first = SyntheticTag::default();
    let second = SyntheticTag {
        tray_uid: first.tray_uid,
        ..SyntheticTag::default()
    };
    shelf.scan(&first, "received").await;

    let lookup = shelf.scan(&second, "lookup").await;
    let opened = shelf.scan(&second, "opened").await;

    assert_eq!(lookup["state"], "sealed");
    assert_eq!(opened["spool"]["id"], lookup["spool"]["id"]);
    assert_eq!(counts(&shelf.server).await, [1, 1, 2, 2]);
    let spools = "SELECT count(DISTINCT spool_id) FROM tag";
    assert_eq!(shelf.server.count(spools).await, 1);
}

#[tokio::test]
async fn two_rolls_of_one_product_are_two_spools() {
    let shelf = Shelf::new().await;

    shelf.scan(&SyntheticTag::default(), "received").await;
    shelf.scan(&SyntheticTag::default(), "received").await;

    assert_eq!(counts(&shelf.server).await, [1, 2, 2, 2]);
}

/// A phone sends its queue when it is home again.
#[tokio::test]
async fn a_queued_scan_takes_its_true_place() {
    let shelf = Shelf::new().await;
    shelf
        .scan_with(&black(), "opened", json!({"scanned_at": T1}))
        .await;

    let result = shelf
        .scan_with(&black(), "received", json!({"scanned_at": T0}))
        .await;

    assert_eq!(result["feedback"], "ok");
    assert_eq!(result["state"], "open");
    assert_eq!(result["spool"]["received_at"], T0);
    assert_eq!(result["spool"]["opened_at"], T1);
}

/// Of two at the same moment, the one that came first counts first.
#[tokio::test]
async fn scans_of_the_same_moment_keep_their_order() {
    let shelf = Shelf::new().await;
    for action in ["received", "opened", "empty"] {
        shelf
            .scan_with(&black(), action, json!({"scanned_at": T0}))
            .await;
    }

    assert_eq!(shelf.spool(1).await["state"], "empty");
    assert_eq!(
        shelf.server.count("SELECT sum(flagged) FROM event").await,
        0
    );
}

/// An event whose time is ahead of the clock doesn't stand before what is recorded after it.
#[tokio::test]
async fn an_event_is_always_recorded_after_the_one_before() {
    let shelf = Shelf::new().await;
    shelf.scan(&black(), "received").await;
    shelf
        .server
        .sql("UPDATE event SET recorded_at = '2099-01-01 00:00:00.999999'")
        .await;

    let opened = shelf.scan(&black(), "opened").await;
    shelf.undo(&opened["event_id"]).await;

    let recorded = "SELECT group_concat(recorded_at, ' ') FROM event";
    assert_eq!(
        shelf.server.value(recorded).await.unwrap(),
        "2099-01-01 00:00:00.999999 2099-01-01 00:00:01.000000 2099-01-01 00:00:01.000001"
    );
}

// --- A scan sent again -------------------------------------------------------------------------

/// The phone sends a scan again when it got no answer. It gets the first answer, whatever
/// happened since.
#[tokio::test]
async fn a_scan_sent_again_changes_nothing_and_gets_the_first_answer() {
    let shelf = Shelf::new().await;
    let body = scan_body(&black(), "opened", json!({"price_minor": 2499}));
    let first = shelf.post_scan(&shelf.scanner, &body).await;
    assert_eq!(first.json()["feedback"], "ok_created");
    shelf.scan(&black(), "empty").await;
    done(
        shelf
            .patch("/api/v1/spools/1", json!({"spool_price_minor": 1999}))
            .await,
    );
    let before = shelf.stored(&TABLES[..4]).await;

    // Whatever else it says: only the ID counts.
    let mut again = body.clone();
    again["action"] = json!("received");
    again["blocks"] = json!([]);
    again["event_id"] = json!(body["event_id"].as_str().unwrap().to_uppercase());
    for body in [&body, &again] {
        let second = shelf.post_scan(&shelf.scanner, body).await;
        assert_eq!((second.status, &second.text), (200, &first.text));
    }

    assert_eq!(shelf.stored(&TABLES[..4]).await, before);
}

/// The phone can lose patience before the first is done.
#[tokio::test]
async fn a_scan_sent_several_times_at_once_counts_once() {
    let shelf = Shelf::new().await;
    let body = scan_body(&black(), "received", json!({}));
    let send_it = || {
        let request = shelf.server.request(Method::POST, SCANS);
        request.bearer_auth(&shelf.scanner).json(&body)
    };

    let statuses = send_together((0..8).map(|_| send_it())).await;

    assert_eq!(statuses, [200; 8]);
    assert_eq!(counts(&shelf.server).await, [1; 4]);
}

#[tokio::test]
async fn an_event_id_that_something_else_has_is_refused() {
    let shelf = Shelf::new().await;
    let other = shelf.add_device("scanner-2", None).await;
    let body = scan_body(&black(), "received", json!({}));
    shelf.post_scan(&shelf.scanner, &body).await;
    let in_use = (409, "event_id is already in use".to_owned());

    let mut theirs = body.clone();
    theirs["device_id"] = json!("scanner-2");
    let answer = shelf.post_scan(&other, &theirs).await;
    assert_eq!(refused(&answer), in_use);

    // One that no scan made has no answer to give again.
    let undo = done(shelf.undo(&body["event_id"]).await);
    let fields = json!({"event_id": undo["revert_event_id"]});
    let same = scan_body(&black(), "received", fields);
    assert_eq!(
        refused(&shelf.post_scan(&shelf.scanner, &same).await),
        in_use
    );
    // A lookup records nothing, so its ID doesn't matter.
    let lookup = json!({"event_id": body["event_id"]});
    shelf.scan_with(&black(), "lookup", lookup).await;

    // A refused scan leaves no trace, also not that the scanner was seen.
    let seen = "SELECT last_seen_at IS NULL FROM device WHERE id = 'scanner-2'";
    assert_eq!(shelf.server.count(seen).await, 1);
    assert_eq!(counts(&shelf.server).await, [1, 1, 1, 2]);
}

// --- Tags that can't be read -------------------------------------------------------------------

#[tokio::test]
async fn an_unreadable_tag_is_kept_by_its_uid() {
    let shelf = Shelf::new().await;
    let tag = |number| same_tag(number, "000000FF");
    let zeros = vec!["00".repeat(16); 48];

    let unread = json!({"read_ok": false, "blocks": []});
    let unread = shelf.scan_with(&tag(1), "received", unread).await;
    assert_json_snapshot!(unread);
    let mut others = Vec::new();
    for (number, fields) in [
        // It says that it couldn't read, so its blocks aren't kept.
        (2, json!({"read_ok": false})),
        (3, json!({"blocks": []})),
        (4, json!({"blocks": zeros})),
        (5, json!({"blocks": ["ab".repeat(16)]})),
        // It disagrees with the blocks, so the read can't be trusted.
        (6, json!({"tag_uid": "deadbeef"})),
        // Again: what is known stays.
        (4, json!({"blocks": ["cd".repeat(16)]})),
    ] {
        others.push(shelf.scan_with(&tag(number), "lookup", fields).await);
    }

    assert!(others.iter().all(|other| *other == unread));
    assert_eq!(counts(&shelf.server).await, [0, 0, 6, 0]);
    assert_snapshot!(shelf.stored(&["tag"]).await);
}

#[tokio::test]
async fn a_failed_read_does_not_erase_a_known_tag() {
    let shelf = Shelf::new().await;
    shelf.scan(&black(), "received").await;
    let before = shelf.stored(&["tag"]).await;

    let unread = json!({"read_ok": false, "blocks": []});
    shelf.scan_with(&black(), "opened", unread).await;

    assert_eq!(shelf.stored(&["tag"]).await, before);
}

/// A tag that couldn't be read at first, and then was.
#[tokio::test]
async fn an_unidentified_tag_becomes_a_spool_s_once_it_is_read() {
    let shelf = Shelf::new().await;
    let unread = json!({"read_ok": false, "blocks": []});
    shelf.scan_with(&black(), "received", unread).await;

    shelf.scan(&black(), "received").await;

    assert_eq!(shelf.review("unidentified_tags").await, [] as [Value; 0]);
    assert_eq!(counts(&shelf.server).await, [1; 4]);
}

#[tokio::test]
async fn blocks_and_a_uid_in_lower_case_are_the_same() {
    let shelf = Shelf::new().await;
    let blocks: Vec<String> = black().data_blocks().unwrap();
    let blocks: Vec<String> = blocks.iter().map(|block| block.to_lowercase()).collect();
    let uid = to_hex(&black().tag_uid).to_lowercase();

    let fields = json!({"blocks": blocks, "tag_uid": uid, "scanned_at": T0});
    shelf.scan_with(&black(), "received", fields).await;
    let lower = shelf.stored(&["tag"]).await;

    let other = Shelf::new().await;
    other.scan(&black(), "received").await;
    assert_eq!(lower, other.stored(&["tag"]).await);
    let payload = "SELECT payload_json FROM event";
    assert_eq!(
        shelf.server.value(payload).await.unwrap(),
        r#"{"tag_uid": "A0B1C201", "linked_placeholder": false}"#
    );
}

// --- Spools added by hand ----------------------------------------------------------------------

/// SQL for a product and a spool of it added by hand, received at `at`.
fn placeholder(product: i64, spool: i64, at: &str) -> String {
    format!(
        "INSERT INTO spool (id, product_id, state, received_at, net_weight_g, grams_left_g,
                            arrival_counted, created_at)
         VALUES ({spool}, {product}, 'sealed', '{at}', 500, 500, 1, '{at}');
         INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged,
                            payload_json)
         VALUES ('3000000000004000800000000000000{spool}', {spool}, 'received', 'ui', '{at}',
                 '{at}', 0, 'null')"
    )
}

/// SQL for a PLA product that a tag hasn't filled in. `known` are its material and variant.
fn product(id: i64, name: &str, known: &str, provisional: bool) -> String {
    let created = "2026-11-01 08:00:00.000000";
    format!(
        "INSERT INTO product (id, material_id, variant_id, filament_type, color_rgba,
                              display_name, low_stock_threshold, provisional, created_at)
         VALUES ({id}, {known}, 'PLA', '000000FF', '{name}', 0, {provisional}, '{created}')"
    )
}

#[tokio::test]
async fn a_first_scan_links_to_the_oldest_spool_added_by_hand() {
    let shelf = Shelf::new().await;
    for statement in [
        product(1, "Black PLA Basic", "'GFA00', 'A00-K00'", false),
        placeholder(1, 1, "2026-11-02 09:00:00.000000"),
        placeholder(1, 2, "2026-11-01 09:00:00.000000"),
        placeholder(1, 3, "2026-11-01 09:00:00.000000"),
    ] {
        shelf.server.sql(&statement).await;
    }

    let lookup = shelf.scan(&black(), "lookup").await;
    let fields = json!({"scanned_at": "2026-11-03T09:00:00Z"});
    let opened = shelf.scan_with(&black(), "opened", fields).await;

    assert_eq!(lookup["placeholder"], true);
    assert_eq!(lookup["spool"]["id"], 2);
    assert_eq!(lookup["state"], "sealed");
    // Flagged, so that a person sees which spool it was taken for.
    assert_eq!(opened["feedback"], "flagged");
    assert_eq!(opened["spool"]["id"], 2);
    assert_eq!(opened["state"], "open");
    assert_eq!(opened["placeholder"], false);
    // It is full of what the tag says, not of what was assumed.
    assert_snapshot!(shelf.stored(&["spool", "event"]).await);
    // The next roll is the next spool.
    let next = shelf.scan(&same_tag(2, "000000FF"), "lookup").await;
    assert_eq!(next["spool"]["id"], 3);
    // One that is known isn't offered another.
    assert_eq!(shelf.scan(&black(), "lookup").await["placeholder"], false);
}

/// Its product was made by hand too, so the tag says what it really is.
#[tokio::test]
async fn a_product_made_by_hand_is_filled_in_by_its_first_tag() {
    let shelf = Shelf::new().await;
    let made = shelf
        .product_made("Black TPU", "pla basic", "000000ff")
        .await;
    let added = shelf.spool_added(made).await;

    let lookup = shelf.scan(&black(), "lookup").await;
    let received = shelf.scan(&black(), "received").await;

    assert_eq!(lookup["placeholder"], true);
    assert_eq!(received["spool"]["id"], added);
    assert_eq!(received["feedback"], "flagged");
    let product = shelf.product(made).await["product"].clone();
    assert_eq!(product["provisional"], false);
    assert_eq!(product["material_id"], "GFA00");
    assert_eq!(product["variant_id"], "A00-K00");
    assert_eq!(product["display_name"], "Black TPU");
    assert_eq!(product["filament_type"], "pla basic");
    assert_eq!(counts(&shelf.server).await[0], 1);
}

#[tokio::test]
async fn a_tag_that_could_be_either_of_two_products_makes_a_new_one() {
    let shelf = Shelf::new().await;
    for name in ["One", "Two"] {
        let made = shelf.product_made(name, "PLA", "000000FF").await;
        // Two spools of one product still count as one.
        shelf.spool_added(made).await;
        shelf.spool_added(made).await;
        if name == "One" {
            let lookup = shelf.scan(&black(), "lookup").await;
            assert_eq!(lookup["product"]["display_name"], "One");
        }
    }

    let result = shelf.scan(&black(), "lookup").await;

    assert_eq!(result["placeholder"], false);
    assert_eq!(result["state"], "unknown");
    assert_eq!(result["product"]["id"], Value::Null);
}

// --- Spools the AMS saw first ------------------------------------------------------------------

/// SQL for a product and its spool as the printer link makes them.
fn seen_by_ams(tag: &SyntheticTag, product: i64, name: &str, color: &str) -> String {
    let tray = to_hex(&tag.tray_uid);
    let at = "2026-11-01 08:00:00.000000";
    format!(
        "INSERT INTO product (id, material_id, filament_type, color_rgba, display_name,
                              low_stock_threshold, provisional, from_ams, created_at)
         VALUES ({product}, 'GFA00', 'PLA', '{color}', '{name}', 0, 1, 1, '{at}');
         INSERT INTO spool (id, tray_uid, product_id, state, received_at, opened_at,
                            remaining_pct, net_weight_g, grams_left_g, arrival_counted, created_at)
         VALUES ({product}, '{tray}', {product}, 'open', '{at}', '{at}', 40, 1000, 400, 1, '{at}');
         INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged,
                            payload_json)
         VALUES ('4000000000004000800000000000000{product}', {product}, 'opened', 'ams', '{at}',
                 '{at}', 1, 'null')"
    )
}

/// The tag fills in the product that the AMS made, and corrects its color.
#[tokio::test]
async fn a_spool_the_ams_saw_first_keeps_its_product_which_the_tag_fills_in() {
    let shelf = Shelf::new().await;
    shelf
        .server
        .sql(&seen_by_ams(&black(), 1, "My black", "010101FF"))
        .await;

    let fields = json!({"scanned_at": "2026-10-31T09:00:00Z"});
    let result = shelf.scan_with(&black(), "received", fields).await;

    assert_eq!(result["spool"]["id"], 1);
    assert_eq!(result["feedback"], "ok");
    assert_snapshot!(shelf.stored(&["product", "spool"]).await);
}

/// The AMS sees the second roll of a product before its tag is scanned.
#[tokio::test]
async fn a_spool_moves_to_its_tag_s_product_and_the_empty_one_goes() {
    let shelf = Shelf::new().await;
    let first = shelf.scan(&black(), "received").await;
    let second = same_tag(2, "000000FF");
    let third = same_tag(3, "000000FF");
    shelf
        .server
        .sql(&seen_by_ams(&second, 2, "PLA Basic #000001", "000001FF"))
        .await;
    shelf
        .server
        .sql(&format!(
            "INSERT INTO spool (id, tray_uid, product_id, state, created_at)
             VALUES (3, '{}', 2, 'open', '2026-11-01 08:00:00.000000')",
            to_hex(&third.tray_uid)
        ))
        .await;

    // The product still has the third spool.
    let moved = shelf.scan(&second, "empty").await;
    assert_eq!(moved["product"]["id"], first["product"]["id"]);
    assert_eq!(counts(&shelf.server).await[0], 2);

    let moved = shelf.scan(&third, "empty").await;
    assert_eq!(moved["product"]["id"], first["product"]["id"]);
    assert_eq!(counts(&shelf.server).await[0], 1);
}

/// With the material and the color of one product from the AMS, whatever the color's case.
#[tokio::test]
async fn another_roll_of_a_product_from_the_ams_fills_it_in() {
    let shelf = Shelf::new().await;
    let seen = same_tag(9, "ABCDEFFF");
    shelf
        .server
        .sql(&seen_by_ams(&seen, 1, "PLA #abcdef", "abcdefff"))
        .await;

    let result = shelf.scan(&same_tag(8, "ABCDEFFF"), "received").await;

    assert_eq!(result["product"]["id"], 1);
    assert_eq!(result["spool"]["id"], 2);
}

/// Two match, so neither is taken.
#[tokio::test]
async fn two_products_from_the_ams_that_match_are_both_left() {
    let shelf = Shelf::new().await;
    for number in [1, 2] {
        let seen = same_tag(number + 10, "000000FF");
        let sql = seen_by_ams(&seen, number.into(), "PLA #000000", "000000FF");
        shelf.server.sql(&sql).await;
    }

    let result = shelf.scan(&black(), "received").await;

    assert_eq!(result["product"]["id"], 3);
}

// --- Grams -------------------------------------------------------------------------------------

/// The net weight and grams left of a spool.
async fn grams(shelf: &Shelf, spool: &Value) -> (Value, Value) {
    let spool = shelf.spool(&spool["spool"]["id"]).await;
    (spool["net_weight_g"].clone(), spool["grams_left_g"].clone())
}

#[rstest]
#[case::received("received", 750, 750)]
#[case::first_scanned_as_opened("opened", 750, 750)]
// It isn't known to have been full.
#[case::first_scanned_as_empty("empty", 750, Value::Null)]
#[case::a_tag_without_a_weight("received", 0, 1000)]
#[tokio::test]
async fn a_new_spool_is_as_full_as_its_tag_says(
    #[case] action: &str,
    #[case] on_tag: u16,
    #[case] left: impl Into<Value>,
) {
    let shelf = Shelf::new().await;
    let tag = SyntheticTag {
        spool_weight_g: on_tag,
        ..SyntheticTag::default()
    };

    let spool = shelf.scan(&tag, action).await;

    let net = if on_tag == 0 { 1000 } else { on_tag };
    assert_eq!(grams(&shelf, &spool).await, (json!(net), left.into()));
}

#[tokio::test]
async fn opening_a_received_spool_keeps_its_grams_left() {
    let shelf = Shelf::new().await;
    let spool = shelf.scan(&black(), "received").await;
    let left = json!({"grams_left_g": 600});
    let path = format!("{SPOOLS}/{}", spool["spool"]["id"]);
    done(shelf.by(&shelf.admin, Method::PATCH, &path, left).await);

    shelf.scan(&black(), "opened").await;

    assert_eq!(grams(&shelf, &spool).await, (json!(1000), json!(600)));
}

/// What was assumed gives way to what the tag says, and a sealed spool is full.
#[tokio::test]
async fn scanning_a_spool_added_by_hand_replaces_the_assumed_weight() {
    let shelf = Shelf::new().await;
    let made = shelf.product_made("TPU Red", "TPU", "FF0000FF").await;
    let added = shelf.spool_added(made).await;
    let tag = SyntheticTag {
        spool_weight_g: 750,
        filament_type: "TPU".to_owned(),
        color_rgba: "FF0000FF".to_owned(),
        ..SyntheticTag::default()
    };

    let result = shelf.scan(&tag, "received").await;

    assert_eq!(result["spool"]["id"], added);
    assert_eq!(grams(&shelf, &result).await, (json!(750), json!(750)));
}

// --- Prices ------------------------------------------------------------------------------------

/// The phone sends the delivery's price with every scan. It counts for a spool that this scan
/// receives.
#[rstest]
#[case(&["received"], Some(1))]
#[case(&["opened"], Some(1))]
#[case(&["empty"], Some(1))]
#[case(&["received", "opened"], Some(1))]
#[case(&["received", "received"], Some(1))]
#[case(&["opened", "received"], Some(1))]
#[tokio::test]
async fn a_price_is_the_spool_s_if_the_scan_receives_it(
    #[case] actions: &[&str],
    #[case] price: Option<i64>,
) {
    let shelf = Shelf::new().await;
    let mut spool = json!(null);

    for (action, price) in actions.iter().zip(1..) {
        let fields = json!({"price_minor": price});
        spool = shelf.scan_with(&black(), action, fields).await;
    }

    let spool = shelf.spool(&spool["spool"]["id"]).await;
    assert_eq!(spool["spool_price_minor"], json!(price));
}

#[tokio::test]
async fn a_scan_without_a_price_or_that_receives_nothing_sets_none() {
    let shelf = Shelf::new().await;
    let spool = shelf.scan(&black(), "opened").await;
    // Flagged: it was open already.
    let fields = json!({"price_minor": 1999});
    let again = shelf.scan_with(&black(), "received", fields).await;
    assert_eq!(again["feedback"], "flagged");

    let spool = shelf.spool(&spool["spool"]["id"]).await;

    assert_eq!(spool["spool_price_minor"], json!(null));
}

#[tokio::test]
async fn a_spool_added_by_hand_keeps_its_price() {
    let shelf = Shelf::new().await;
    let made = shelf.scan(&SyntheticTag::default(), "received").await;
    let product = made["product"]["id"].as_i64().unwrap();
    let added = shelf.spool_added(product).await;
    let price = json!({"spool_price_minor": 1450});
    done(shelf.patch(&format!("{SPOOLS}/{added}"), price).await);

    let fields = json!({"price_minor": 1999});
    let result = shelf
        .scan_with(&SyntheticTag::default(), "received", fields)
        .await;

    assert_eq!(result["spool"]["id"], added);
    assert_eq!(shelf.spool(added).await["spool_price_minor"], 1450);
}

/// The phone fills its price field with it.
#[tokio::test]
async fn a_lookup_gives_the_product_s_default_price() {
    let shelf = Shelf::new().await;
    shelf.scan(&SyntheticTag::default(), "received").await;
    let price = json!({"default_price_minor": 1999});
    done(shelf.patch(&format!("{PRODUCTS}/1"), price).await);

    let fields = json!({"price_minor": 5});
    let result = shelf.scan_with(&black(), "lookup", fields).await;

    assert_eq!(result["product"]["default_price_minor"], 1999);
    assert_eq!(result["spool"], json!(null));
}

// --- On order ----------------------------------------------------------------------------------

#[tokio::test]
async fn each_spool_that_arrives_takes_one_off_on_order() {
    let shelf = Shelf::new().await;
    let first = shelf.scan(&SyntheticTag::default(), "received").await;
    assert_eq!(first["on_order"], json!(null));
    let ordered = "/api/v1/shopping-list/items/1/ordered";
    done(shelf.post(ordered, json!({"spools": 2})).await);
    let on_order = async || shelf.product(1).await["on_order"].clone();
    assert_eq!(on_order().await, 2);
    let lookup = shelf.scan(&SyntheticTag::default(), "lookup").await;
    assert_eq!(lookup["on_order"], json!(null));

    let body = scan_body(&black(), "opened", json!({}));
    let second = shelf.post_scan(&shelf.scanner, &body).await;
    assert_eq!(second.json()["on_order"], json!({"still_on_order": 1}));
    // The spool arrives once.
    assert_eq!(shelf.scan(&black(), "empty").await["on_order"], json!(null));
    assert_eq!(
        shelf.post_scan(&shelf.scanner, &body).await.text,
        second.text
    );
    let third = shelf.scan(&SyntheticTag::default(), "received").await;
    assert_eq!(third["on_order"], json!({"still_on_order": 0}));
    let fourth = shelf.scan(&SyntheticTag::default(), "received").await;
    assert_eq!(fourth["on_order"], json!(null));
    assert_eq!(on_order().await, 0);

    // Undoing the arrival gives the one back, and the spool can arrive again.
    done(shelf.undo(&third["event_id"]).await);
    assert_eq!(on_order().await, 1);
    done(shelf.undo(&fourth["event_id"]).await);
    assert_eq!(on_order().await, 1);
    let spool = &third["spool"]["id"];
    let received = json!({"action": "received"});
    done(
        shelf
            .post(&format!("{SPOOLS}/{spool}/events"), received)
            .await,
    );
    assert_eq!(on_order().await, 0);
}

/// An empty spool never was in stock.
#[tokio::test]
async fn a_spool_first_scanned_as_empty_does_not_arrive() {
    let shelf = Shelf::new().await;
    shelf.scan(&SyntheticTag::default(), "received").await;
    let ordered = "/api/v1/shopping-list/items/1/ordered";
    done(shelf.post(ordered, json!({"spools": 1})).await);

    let result = shelf.scan(&black(), "empty").await;

    assert_eq!(result["on_order"], json!(null));
    assert_eq!(shelf.product(1).await["on_order"], 1);
}

// --- Who may scan ------------------------------------------------------------------------------

#[tokio::test]
async fn only_scanners_may_scan() {
    let shelf = Shelf::new().await;
    let machine = shelf.server.machine_token("admin").await;
    let body = scan_body(&black(), "lookup", json!({}));
    let request = || shelf.server.request(Method::POST, SCANS).json(&body);

    let token = send(request().bearer_auth(machine)).await;
    assert_eq!(
        refused(&token),
        (403, "only scanners can use this endpoint".to_owned())
    );
    // A session isn't even looked at, so it doesn't need the header for writes.
    let session = request().header("Cookie", cookie(&shelf.admin));
    for nobody in [request(), session, request().bearer_auth("rcd_unknown")] {
        let nobody = send(nobody).await;
        assert_eq!(nobody.status, 401);
        assert_eq!(nobody.headers[WWW_AUTHENTICATE], "Bearer");
    }
    let outside = request().header("X-Forwarded-For", "203.0.113.7");
    let outside = send(outside.bearer_auth(&shelf.scanner)).await;
    assert_eq!(outside.status, 403);
    assert_eq!(
        outside.header("x-rollcall-refused"),
        Some("local-network-only")
    );
    let revoke = "UPDATE device SET revoked_at = '2026-11-01 09:00:00.000000'";
    shelf.server.sql(revoke).await;
    assert_eq!(shelf.post_scan(&shelf.scanner, &body).await.status, 401);
}

#[tokio::test]
async fn a_scanner_names_itself() {
    let shelf = Shelf::new().await;
    shelf.add_device("scanner-2", None).await;

    let body = scan_body(&black(), "lookup", json!({"device_id": "scanner-2"}));
    let answer = shelf.post_scan(&shelf.scanner, &body).await;

    let detail = "device_id does not match the token".to_owned();
    assert_eq!(refused(&answer), (403, detail));
}

/// A user's phone may do what the user may, from the moment that changes.
#[tokio::test]
async fn a_phone_s_scans_follow_its_user_s_role() {
    let shelf = Shelf::new().await;
    let received = json!({"scanned_at": "2026-10-31T09:00:00Z"});
    shelf.scan_with(&black(), "received", received).await;
    let phone = shelf.add_device("pixel", Some("editor")).await;
    let scan = async |action: &str, fields: Value| {
        let mut body = scan_body(&black(), action, fields);
        if body["device_id"] == "scanner-1" {
            body["device_id"] = json!("pixel");
        }
        shelf.post_scan(&phone, &body).await
    };

    let opened = scan("opened", json!({"scanned_at": T0})).await;
    assert_eq!(opened.status, 200, "{}", opened.text);
    let who = "SELECT source || ' ' || device_id || ' ' || username FROM event
               JOIN user ON user.id = event.user_id";
    assert_eq!(
        shelf.server.value(who).await.unwrap(),
        "scanner pixel editor"
    );

    let role = "UPDATE user SET role = 'viewer' WHERE username = 'editor'";
    shelf.server.sql(role).await;
    let detail = "this phone's account can look spools up but not record them".to_owned();
    assert_eq!(
        refused(&scan("empty", json!({})).await),
        (403, detail.clone())
    );
    // The scanner's name is looked at first.
    let other = scan("empty", json!({"device_id": "scanner-9"})).await;
    assert_eq!(refused(&other).1, "device_id does not match the token");
    let undo = support::shelf::undo_path(&opened.json()["event_id"]);
    let undo = shelf
        .server
        .request(Method::POST, &undo)
        .bearer_auth(&phone);
    assert_eq!(refused(&send(undo).await), (403, detail));
    let known = scan("lookup", json!({})).await.json();
    assert_json_snapshot!(known);
    let mut unknown = scan_body(&SyntheticTag::default(), "lookup", json!({}));
    unknown["device_id"] = json!("pixel");
    let unknown = shelf.post_scan(&phone, &unknown).await.json();
    assert_eq!(unknown["actions"], json!([null, null, "cancel"]));
    assert_eq!(unknown["suggested"], json!(null));

    let disable = "UPDATE user SET disabled_at = '2026-11-01 09:00:00.000000'
                   WHERE username = 'editor'";
    shelf.server.sql(disable).await;
    assert_eq!(scan("lookup", json!({})).await.status, 401);
}

// --- What a scan may hold ----------------------------------------------------------------------

#[tokio::test]
async fn what_is_wrong_with_a_scan_is_told() {
    let shelf = Shelf::new().await;
    let zeros = "00".repeat(16);
    let mut said = String::new();
    for fields in [
        json!({"tag_uid": "XYZ"}),
        json!({"tag_uid": "A1B2C3D4E5"}),
        json!({"tag_uid": "A1B2C3D4\n"}),
        json!({"tag_uid": 12345678}),
        json!({"tag_uid": null, "read_ok": null, "blocks": null}),
        json!({"blocks": vec![&zeros; 49]}),
        json!({"blocks": ["zz".repeat(16), zeros, "00".repeat(15), 5, null]}),
        json!({"blocks": "00"}),
        json!({"action": "destroy"}),
        json!({"action": "RECEIVED"}),
        json!({"event_id": "not-a-uuid"}),
        json!({"event_id": 5}),
        json!({"event_id": ""}),
        json!({"device_id": "Bad Id!"}),
        json!({"device_id": "-a"}),
        json!({"device_id": "a".repeat(65)}),
        json!({"device_id": ""}),
        json!({"scanned_at": "2026-11-05T12:00:00"}),
        json!({"scanned_at": "2026-11-05"}),
        json!({"scanned_at": "yesterday"}),
        json!({"scanned_at": "2026-13-05T12:00:00Z"}),
        json!({"scanned_at": "2026-11-05T25:00:00Z"}),
        json!({"scanned_at": "2026-11-05T12:00:00+25:00"}),
        json!({"scanned_at": "2026-11-05T12:00:00Z "}),
        json!({"scanned_at": ""}),
        json!({"scanned_at": 1_793_523_600}),
        json!({"scanned_at": 1.5}),
        json!({"scanned_at": true}),
        json!({"scanned_at": []}),
        json!({"fw_version": "x".repeat(33)}),
        json!({"fw_version": 1}),
        json!({"price_minor": -1}),
        json!({"price_minor": 10_000_001}),
        json!({"price_minor": 24.99}),
        json!({"price_minor": 24.0}),
        json!({"price_minor": "2499"}),
        json!({"price_minor": true}),
        json!({"unexpected": "field", "read_ok": "maybe", "price_minor": []}),
    ] {
        let mut body = scan_body(&black(), "lookup", json!({}));
        for (name, value) in fields.as_object().unwrap() {
            body[name] = value.clone();
        }
        let answer = shelf.post_scan(&shelf.scanner, &body).await;
        let told = if answer.status == 200 {
            "taken".to_owned()
        } else {
            answer.json()["detail"].to_string()
        };
        let mut sent = fields.to_string();
        if sent.len() > 300 {
            sent = "(long)".to_owned();
        }
        said += &format!("{sent}\n{} {told}\n\n", answer.status);
    }
    let nothing = shelf.post_scan(&shelf.scanner, &json!({})).await;
    said += &format!("{{}}\n{} {}\n", nothing.status, nothing.text);
    assert_snapshot!(said);
    assert_eq!(counts(&shelf.server).await, [0; 4]);
}

/// The ways in which an event's ID and time can be written.
#[tokio::test]
async fn an_id_and_a_time_can_be_written_in_several_ways() {
    let shelf = Shelf::new().await;
    let mut said = String::new();
    for (number, id) in [
        "20000000-0000-4000-8000-0000000a0001",
        "200000000000400080000000000a0002",
        "{20000000-0000-4000-8000-0000000a0003}",
        "urn:uuid:20000000-0000-4000-8000-0000000A0004",
        // Any 128 bits will do.
        "00000000-0000-0000-0000-000000000000",
    ]
    .into_iter()
    .enumerate()
    {
        let tag = same_tag(u8::try_from(number).unwrap(), "000000FF");
        let result = shelf
            .scan_with(&tag, "received", json!({"event_id": id}))
            .await;
        said += &format!("{id}: {}\n", result["event_id"]);
    }
    for at in [
        json!("2026-11-05T12:00:00Z"),
        json!("2026-11-05 12:00:00z"),
        json!("2026-11-05t12:00+01:00"),
        json!("2026-11-05T12:00:00.5-0930"),
        json!("2026-11-05T12:00:00.123456789+00:00"),
        json!("2026-11-05T00:30:00+14:00"),
        json!("1793523600"),
        json!(1_793_523_600),
        json!(1_793_523_600_250_i64),
        json!(1_793_523_600.75),
    ] {
        let tag = SyntheticTag::default();
        let result = shelf
            .scan_with(&tag, "received", json!({"scanned_at": at}))
            .await;
        said += &format!("{at}: {}\n", result["spool"]["received_at"]);
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_large_scan_is_refused() {
    let shelf = Shelf::new().await;
    let request = shelf.server.request(Method::POST, SCANS);
    let body = format!("{{\"event_id\": \"{}\"}}", "a".repeat(20_000));

    let request = request.header(CONTENT_TYPE, "application/json").body(body);
    let answer = send(request.bearer_auth(&shelf.scanner)).await;

    assert_eq!(answer.status, 413);
}

/// What is on a tag says whose spool it is, so it stays out of the log.
#[tokio::test]
async fn nothing_from_a_tag_is_logged() {
    let shelf = Shelf::new().await;
    let tag = SyntheticTag::default();
    for (action, fields) in [
        ("lookup", json!({})),
        ("received", json!({})),
        ("opened", json!({"read_ok": false, "blocks": []})),
        ("opened", json!({"tag_uid": "DEADBEEF"})),
    ] {
        shelf.scan_with(&tag, action, fields).await;
    }

    let log = shelf.server.program.log().to_uppercase();

    let block = &tag.data_blocks().unwrap()[1];
    for secret in [&to_hex(&tag.tag_uid), &to_hex(&tag.tray_uid), block] {
        assert!(!log.contains(secret.as_str()));
    }
    assert!(!log.contains("DEADBEEF"));
}
