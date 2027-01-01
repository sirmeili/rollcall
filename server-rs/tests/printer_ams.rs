//! What a printer's AMS reports does to the stock, over MQTT from the fake printer.
//!
//! - A tray UID seen for the first time is a new spool, opened by the AMS and flagged for review.
//!   Its product is the one with the tray's material and color, or a new provisional one.
//! - A known spool that the AMS never opened, sealed or unknown, is opened by it, once.
//! - The remaining percent sets the grams left, and brings back a dismissed Likely empty.
//! - Each slot says what is loaded in it.

mod support;

use insta::assert_snapshot;
use serde_json::json;
use support::answer::send;
use support::fake_broker::FakeBroker;
use support::printers::{Watched, ams, report, until_stored};
use support::server::Server;

const BLACK: &str = "A1B2C3D4E5F60718293A4B5C6D7E8F90";
const GRAY: &str = "0F1E2D3C4B5A69788796A5B4C3D2E1F0";

struct Ams {
    server: Server,
    broker: FakeBroker,
    admin: String,
}

impl Ams {
    async fn start() -> Self {
        let server = Server::start();
        let admin = server.machine_token("admin").await;
        Self {
            server,
            broker: FakeBroker::start(),
            admin,
        }
    }

    async fn printer(&self) -> Watched<'_> {
        Watched::add(&self.server, &self.admin, &self.broker, "P1S", "01P00A1").await
    }
}

/// Each spool: its tray UID, state, what the AMS says is left, its weights, and its product.
async fn spools(server: &Server) -> String {
    let query = "SELECT coalesce(group_concat(line, char(10)), 'no spools') FROM (
                     SELECT spool.id || ' ' || coalesce(tray_uid, '-') || ' '
                            || coalesce(state, 'unknown') || ' '
                            || coalesce(remaining_pct || '%', '?%') || ' net '
                            || coalesce(net_weight_g, '?') || ' left '
                            || coalesce(grams_left_g, '?') || ' opened '
                            || iif(opened_at IS NULL, 'no', 'yes')
                            || iif(likely_empty_dismissed_at IS NULL, '', ' dismissed') || ': '
                            || product.id || ' ' || display_name || ' ' || filament_type || ' '
                            || color_rgba || ' ' || coalesce(material_id, '-') || ' '
                            || coalesce(variant_id, '-')
                            || iif(provisional, ' provisional', '')
                            || iif(from_ams, ' from the AMS', '') AS line
                     FROM spool JOIN product ON product.id = product_id ORDER BY spool.id)";
    server.value(query).await.unwrap()
}

/// Each event: its spool, what it was, by whom, whether it is flagged, and what it says.
async fn events(server: &Server) -> String {
    let query = "SELECT coalesce(group_concat(line, char(10)), 'no events') FROM (
                     SELECT spool_id || ' ' || type || ' ' || source || iif(flagged, ' flagged', '')
                            || ' ' || coalesce(payload_json, '-')
                            || iif(reverted_by IS NULL, '', ' undone') AS line
                     FROM event ORDER BY recorded_at, rowid)";
    server.value(query).await.unwrap()
}

/// Each slot: where, what is loaded, and its spool.
async fn slots(server: &Server) -> String {
    let query = "SELECT coalesce(group_concat(line, char(10)), 'no slots') FROM (
                     SELECT ams_index || '/' || tray_index || ' ' || coalesce(tray_uuid, '-') || ' '
                            || coalesce(spool_id, '-') || ' ' || coalesce(filament_type, '-') || ' '
                            || coalesce(color_rgba, '-') || ' ' || coalesce(remaining_pct, '-')
                            AS line
                     FROM printer_slot ORDER BY ams_index, tray_index)";
    server.value(query).await.unwrap()
}

async fn stored_when(server: &Server, count_query: &str, expected: i64) {
    until_stored(server, count_query, &expected.to_string()).await;
}

#[tokio::test]
async fn new_tray_uids_become_open_spools_flagged_for_review() {
    let test = Ams::start().await;
    let printer = test.printer().await;

    printer.say(&report("pushall.json"));

    stored_when(&test.server, "SELECT count(*) FROM printer_slot", 4).await;
    let id = printer.id;
    let stored = format!(
        "{}\n\n{}\n\n{}",
        spools(&test.server).await,
        events(&test.server).await,
        slots(&test.server).await
    );
    assert_snapshot!(stored.replace(&format!("\"printer_id\": {id}"), "\"printer_id\": ID"));
}

#[tokio::test]
async fn an_unchanged_report_writes_nothing_and_a_change_is_written() {
    let test = Ams::start().await;
    let printer = test.printer().await;
    printer.say(&report("pushall.json"));
    stored_when(&test.server, "SELECT count(*) FROM printer_slot", 4).await;
    let times = "SELECT group_concat(updated_at, ' ')
                 FROM (SELECT updated_at FROM printer_slot ORDER BY tray_index)";
    let before = test.server.value(times).await.unwrap();

    printer.say(&report("pushall.json"));
    printer.say(&report("remain-delta.json"));

    let black = format!("SELECT remaining_pct FROM spool WHERE tray_uid = '{BLACK}'");
    until_stored(&test.server, &black, "80").await;
    assert_eq!(test.server.count("SELECT count(*) FROM event").await, 2);
    let after = test.server.value(times).await.unwrap();
    let before: Vec<&str> = before.split(' ').collect();
    let after: Vec<&str> = after.split(' ').collect();
    // Two words each: the day and the time.
    let same: Vec<bool> = (0..4)
        .map(|slot| before[2 * slot + 1] == after[2 * slot + 1])
        .collect();
    assert_eq!(same, [false, true, true, true]);
    assert_snapshot!(slots(&test.server).await);
}

#[tokio::test]
async fn an_unloaded_slot_forgets_its_spool_and_a_removed_unit_its_slots() {
    let test = Ams::start().await;
    let printer = test.printer().await;
    printer.say(&report("pushall.json"));
    printer.say(&report("unloaded.json"));

    until_stored(
        &test.server,
        "SELECT coalesce(spool_id, 'none') FROM printer_slot WHERE tray_index = 3",
        "none",
    )
    .await;
    assert_snapshot!("unloaded", slots(&test.server).await);
    let gray = format!("SELECT state FROM spool WHERE tray_uid = '{GRAY}'");
    assert_eq!(test.server.value(&gray).await.as_deref(), Some("open"));

    printer.say(r#"{"print": {"ams": {"ams": []}}}"#);

    stored_when(&test.server, "SELECT count(*) FROM printer_slot", 0).await;
}

/// Black PLA Basic, as a tag would have made it.
const BLACK_PRODUCT: &str = "
    INSERT INTO product (id, material_id, variant_id, filament_type, color_rgba, display_name,
                         low_stock_threshold, provisional, created_at)
    VALUES (1, 'GFA00', 'A00-K00', 'PLA', '000000FF', 'Black PLA Basic', 0, 0,
            '2026-11-01 08:00:00.000000')";

#[tokio::test]
async fn a_new_spool_is_of_the_one_product_with_its_material_and_color() {
    let test = Ams::start().await;
    test.server.sql(BLACK_PRODUCT).await;
    let printer = test.printer().await;

    printer.say(&report("pushall.json"));

    stored_when(&test.server, "SELECT count(*) FROM spool", 2).await;
    assert_snapshot!(spools(&test.server).await);
}

/// A spool first seen by the AMS has arrived, as a scanned one has.
#[tokio::test]
async fn a_spool_the_ams_sees_first_takes_one_off_what_is_on_order() {
    let test = Ams::start().await;
    test.server.sql(BLACK_PRODUCT).await;
    test.server
        .sql("INSERT INTO shopping_list_item (product_id, on_order) VALUES (1, 2)")
        .await;
    let printer = test.printer().await;

    printer.say(&report("pushall.json"));

    stored_when(&test.server, "SELECT count(*) FROM spool", 2).await;
    let on_order = "SELECT on_order FROM shopping_list_item WHERE product_id = 1";
    assert_eq!(test.server.value(on_order).await.unwrap(), "1");
}

#[tokio::test]
async fn several_products_with_its_material_and_color_give_a_provisional_one() {
    let test = Ams::start().await;
    test.server.sql(BLACK_PRODUCT).await;
    test.server
        .sql(&BLACK_PRODUCT.replace("(1, 'GFA00', 'A00-K00'", "(2, 'GFA00', 'A00-K01'"))
        .await;
    let printer = test.printer().await;

    printer.say(&report("pushall.json"));

    stored_when(&test.server, "SELECT count(*) FROM spool", 2).await;
    assert_snapshot!(spools(&test.server).await);
}

#[tokio::test]
async fn a_provisional_product_keeps_the_trays_material_and_is_used_again() {
    let test = Ams::start().await;
    let printer = test.printer().await;
    let tray = |uid: &str, remain: i64| {
        json!({"tray_uuid": uid, "tray_info_idx": "GFA00", "tray_type": "PLA",
               "tray_sub_brands": "PLA Basic", "tray_color": "000000FF", "remain": remain})
    };

    printer.say(&ams(&[tray(BLACK, 60), tray(GRAY, 80)]));

    stored_when(&test.server, "SELECT count(*) FROM spool", 2).await;
    assert_snapshot!(spools(&test.server).await);
}

#[tokio::test]
async fn a_tray_that_says_little_still_gets_a_product() {
    let test = Ams::start().await;
    let printer = test.printer().await;

    printer.say(&ams(&[json!({"tray_uuid": BLACK})]));

    stored_when(&test.server, "SELECT count(*) FROM spool", 1).await;
    assert_snapshot!(spools(&test.server).await);
}

/// A sealed spool of Black PLA Basic, with the tray UID `BLACK`, received by hand.
const SEALED: &str = "
    INSERT INTO spool (id, tray_uid, product_id, state, received_at, net_weight_g, grams_left_g,
                       created_at)
    VALUES (1, 'A1B2C3D4E5F60718293A4B5C6D7E8F90', 1, 'sealed', '2026-10-29 09:00:00.000000',
            1000, 1000, '2026-10-29 09:00:00.000000');
    INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged)
    VALUES ('00000000000000000000000000000001', 1, 'received', 'ui',
            '2026-10-29 09:00:00.000000', '2026-10-29 09:00:00.000000', 0)";

#[tokio::test]
async fn a_sealed_spool_is_opened_by_the_ams_without_a_flag() {
    let test = Ams::start().await;
    test.server.sql(BLACK_PRODUCT).await;
    test.server.sql(SEALED).await;
    let printer = test.printer().await;

    printer.say(&report("pushall.json"));

    stored_when(&test.server, "SELECT count(*) FROM spool", 2).await;
    let id = printer.id;
    let stored = format!(
        "{}\n\n{}",
        spools(&test.server).await,
        events(&test.server).await
    );
    assert_snapshot!(stored.replace(&format!("\"printer_id\": {id}"), "\"printer_id\": ID"));
}

#[tokio::test]
async fn an_undone_ams_opened_is_not_recorded_again() {
    let test = Ams::start().await;
    test.server.sql(BLACK_PRODUCT).await;
    test.server.sql(SEALED).await;
    let printer = test.printer().await;
    printer.say(&report("pushall.json"));
    stored_when(&test.server, "SELECT count(*) FROM spool", 2).await;
    let opened = "SELECT id FROM event WHERE source = 'ams' AND spool_id = 1";
    let opened = test.server.value(opened).await.unwrap();
    let path = format!("/api/v1/events/{opened}/revert");
    let undo = test.server.request(reqwest::Method::POST, &path);
    let undone = send(undo.bearer_auth(&test.admin).json(&json!({}))).await;
    assert_eq!(undone.status, 200, "{}", undone.text);

    printer.say(&report("remain-delta.json"));

    until_stored(
        &test.server,
        "SELECT remaining_pct FROM spool WHERE id = 1",
        "80",
    )
    .await;
    let state = test
        .server
        .value("SELECT state FROM spool WHERE id = 1")
        .await;
    assert_eq!(state.as_deref(), Some("sealed"));
    let count = "SELECT count(*) FROM event WHERE spool_id = 1";
    assert_eq!(test.server.count(count).await, 3);
}

#[tokio::test]
async fn an_open_or_empty_spool_gets_no_new_event() {
    for action in ["opened", "empty"] {
        let test = Ams::start().await;
        test.server.sql(BLACK_PRODUCT).await;
        test.server.sql(SEALED).await;
        let (state, emptied) = if action == "empty" {
            ("empty", "'2026-10-31 09:00:00.000000'")
        } else {
            ("open", "NULL")
        };
        test.server
            .sql(&format!(
                "UPDATE spool SET state = '{state}', opened_at = '2026-10-30 09:00:00.000000',
                                  emptied_at = {emptied};
                 INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged)
                 VALUES ('00000000000000000000000000000002', 1, 'opened', 'ui',
                         '2026-10-30 09:00:00.000000', '2026-10-30 09:00:00.000000', 0);
                 INSERT INTO event (id, spool_id, type, source, occurred_at, recorded_at, flagged)
                 SELECT '00000000000000000000000000000003', 1, 'empty', 'ui',
                        '2026-10-31 09:00:00.000000', '2026-10-31 09:00:00.000000', 0
                 WHERE '{action}' = 'empty'"
            ))
            .await;
        let printer = test.printer().await;

        printer.say(&report("pushall.json"));

        stored_when(&test.server, "SELECT count(*) FROM spool", 2).await;
        let count = "SELECT count(*) FROM event WHERE spool_id = 1";
        let expected = if action == "empty" { 3 } else { 2 };
        assert_eq!(test.server.count(count).await, expected, "{action}");
    }
}

#[tokio::test]
async fn review_lists_spools_at_nothing_and_more_brings_back_a_dismissed_one() {
    let test = Ams::start().await;
    let printer = test.printer().await;
    printer.say(&report("pushall.json"));
    stored_when(&test.server, "SELECT count(*) FROM spool", 2).await;
    let viewer = test.server.machine_token("viewer").await;
    let review = || async {
        let answer = send(test.server.get("/api/v1/review").bearer_auth(&viewer)).await;
        let likely = answer.json()["likely_empty"].clone();
        let ids: Vec<i64> = likely
            .as_array()
            .unwrap()
            .iter()
            .map(|spool| spool["id"].as_i64().unwrap())
            .collect();
        ids
    };
    let gray = format!("SELECT id FROM spool WHERE tray_uid = '{GRAY}'");
    let gray = test.server.count(&gray).await;
    assert_eq!(review().await, [gray]);
    test.server
        .sql(&format!(
            "UPDATE spool SET likely_empty_dismissed_at = '2026-11-01 10:00:00.000000'
             WHERE id = {gray}"
        ))
        .await;
    assert_eq!(review().await, Vec::<i64>::new());

    // Nothing more: it stays dismissed.
    printer.say(&ams(&[
        json!({}),
        json!({}),
        json!({}),
        json!({"tray_uuid": GRAY, "remain": 0}),
    ]));
    stored_when(
        &test.server,
        "SELECT count(*) FROM printer_slot WHERE spool_id IS NOT NULL",
        1,
    )
    .await;
    let dismissed = format!(
        "SELECT count(*) FROM spool WHERE id = {gray}
                             AND likely_empty_dismissed_at IS NOT NULL"
    );
    assert_eq!(test.server.count(&dismissed).await, 1);

    printer.say(&ams(&[
        json!({}),
        json!({}),
        json!({}),
        json!({"tray_uuid": GRAY, "remain": 40}),
    ]));

    until_stored(
        &test.server,
        &format!(
            "SELECT remaining_pct || ' ' || coalesce(likely_empty_dismissed_at, 'shown')
                  FROM spool WHERE id = {gray}"
        ),
        "40 shown",
    )
    .await;
}

#[tokio::test]
async fn a_spool_at_more_than_nothing_is_not_likely_empty() {
    let test = Ams::start().await;
    let printer = test.printer().await;

    printer.say(&ams(&[
        json!({"tray_uuid": BLACK, "tray_color": "000000FF", "remain": 5}),
    ]));

    stored_when(&test.server, "SELECT count(*) FROM spool", 1).await;
    let viewer = test.server.machine_token("viewer").await;
    let answer = send(test.server.get("/api/v1/review").bearer_auth(&viewer)).await;
    assert_eq!(answer.json()["likely_empty"], json!([]));
}

#[tokio::test]
async fn a_real_p1s_report_tracks_the_spool_in_its_ams_ht() {
    let test = Ams::start().await;
    test.server.sql(BLACK_PRODUCT).await;
    let printer = test.printer().await;

    printer.say(&report("p1s-pushall.json"));

    stored_when(&test.server, "SELECT count(*) FROM spool", 5).await;
    let id = printer.id;
    let stored = format!(
        "{}\n\n{}\n\n{}",
        spools(&test.server).await,
        events(&test.server).await,
        slots(&test.server).await
    );
    assert_snapshot!(stored.replace(&format!("\"printer_id\": {id}"), "\"printer_id\": ID"));
}

// --- Grams left ----------------------------------------------------------------------------------

fn black_at(remain: Option<i64>) -> String {
    let mut tray = json!({"tray_uuid": BLACK, "tray_info_idx": "GFA00", "tray_type": "PLA",
                          "tray_sub_brands": "PLA Basic", "tray_color": "000000FF"});
    if let Some(remain) = remain {
        tray["remain"] = json!(remain);
    }
    ams(&[tray])
}

#[tokio::test]
async fn the_remaining_percent_sets_the_grams_left_over_a_figure_by_hand() {
    let test = Ams::start().await;
    test.server.sql(BLACK_PRODUCT).await;
    test.server.sql(SEALED).await;
    test.server
        .sql("UPDATE spool SET net_weight_g = 750, grams_left_g = 750")
        .await;
    let printer = test.printer().await;

    printer.say(&black_at(Some(40)));
    until_stored(
        &test.server,
        "SELECT state || ' ' || grams_left_g FROM spool",
        "open 300",
    )
    .await;
    let body = json!({"net_weight_g": 750, "grams_left_g": 500});
    let path = "/api/v1/spools/1";
    let edit = test.server.request(reqwest::Method::PATCH, path);
    let edited = send(edit.bearer_auth(&test.admin).json(&body)).await;
    assert_eq!(edited.status, 200, "{}", edited.text);

    printer.say(&black_at(Some(20)));

    until_stored(&test.server, "SELECT grams_left_g FROM spool", "150").await;
}

#[tokio::test]
async fn a_spool_the_ams_sees_first_takes_the_usual_weight() {
    for (remain, expected) in [(Some(50), "1000 500"), (None, "1000 ?")] {
        let test = Ams::start().await;
        let printer = test.printer().await;

        printer.say(&black_at(remain));

        let query = "SELECT net_weight_g || ' ' || coalesce(grams_left_g, '?') FROM spool";
        until_stored(&test.server, query, expected).await;
    }
}

#[tokio::test]
async fn a_spool_the_ams_sees_first_takes_the_one_weight_its_color_is_sold_in() {
    for (sizes, expected) in [
        (vec![500.0], "500 250"),
        (vec![500.0, 250.0], "1000 500"),
        (vec![500.0, 500.0], "500 250"),
    ] {
        let test = Ams::start().await;
        let sizes: Vec<String> = sizes
            .iter()
            .enumerate()
            .map(|(n, weight)| format!("('s{n}', 'v', {weight}, 0, NULL, 0, '[]', '[]')"))
            .collect();
        test.server
            .sql(&format!(
                "INSERT INTO catalog_brand (uuid, name, moved_from) VALUES ('b', 'Bambu Lab', '[]');
                 INSERT INTO catalog_filament (uuid, brand_uuid, position, name, material,
                                               moved_from)
                 VALUES ('f', 'b', 0, 'PLA Basic', 'PLA', '[]');
                 INSERT INTO catalog_variant (uuid, filament_uuid, position, name, color_hex,
                                              extra_hexes, gradient, discontinued, moved_from)
                 VALUES ('v', 'f', 0, 'Black', '000000', '[]', 0, 0, '[]');
                 INSERT INTO catalog_size (uuid, variant_uuid, filament_weight, refill,
                                           article_number, discontinued, purchase_links,
                                           moved_from)
                 VALUES {};
                 {BLACK_PRODUCT};
                 UPDATE product SET catalog_manual_uuid = 'v'",
                sizes.join(", ")
            ))
            .await;
        let printer = test.printer().await;

        printer.say(&black_at(Some(50)));

        let query = "SELECT net_weight_g || ' ' || coalesce(grams_left_g, '?') FROM spool";
        until_stored(&test.server, query, expected).await;
    }
}

#[tokio::test]
async fn more_grams_from_the_ams_queue_a_request_that_waits_for_them() {
    let desk = support::requests::Desk::new().await;
    // Spool 1, of the black that request 1 asks for, is in the AMS at 20%.
    desk.sql(format!("UPDATE spool SET tray_uid = '{BLACK}', remaining_pct = 20,
                                       grams_left_g = 200 WHERE id = 1; DELETE FROM spool WHERE id = 2"))
        .await;
    let broker = FakeBroker::start();
    let admin = desk.shelf.server.machine_token("admin").await;
    let printer = Watched::moved_here(&desk.shelf.server, &admin, &broker, 1, "TEST0001").await;
    let id = desk.submitted(json!({})).await;
    let waiting = desk.approved(id, &[500]).await;
    assert_eq!(waiting["status"], "waiting_on_filament", "{waiting}");

    printer.say(&black_at(Some(60)));

    until_stored(
        &desk.shelf.server,
        &format!("SELECT status FROM print_request WHERE id = {id}"),
        "queued",
    )
    .await;
    let seen = desk.seen(&desk.admin, id).await;
    let entry = &seen["history"][0];
    assert_eq!(
        json!([
            entry["username"],
            entry["from_value"],
            entry["to_value"],
            entry["automatic"]
        ]),
        json!([null, "waiting_on_filament", "queued", true])
    );
}
