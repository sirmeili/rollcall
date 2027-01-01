//! Changes to spools by hand: `POST` and `PATCH /spools`, and `POST /spools/{id}/events`.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use rollcall::decoder::SyntheticTag;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::send;
use support::program::ADMIN_TOKEN;
use support::shelf::{PRODUCTS, SPOOLS, Shelf, done, refused, same_tag, told};

const T0: &str = "2026-11-01T09:00:00Z";

/// A shelf with one received spool, with the ID 1.
async fn with_spool() -> Shelf {
    let shelf = Shelf::new().await;
    let fields = json!({"scanned_at": T0});
    shelf
        .scan_with(&same_tag(1, "000000FF"), "received", fields)
        .await;
    shelf
}

fn spool(id: i64) -> String {
    format!("{SPOOLS}/{id}")
}

// --- Editing a spool ---------------------------------------------------------------------------

#[tokio::test]
async fn only_what_is_sent_changes() {
    let shelf = with_spool().await;
    let mut said = String::new();

    for body in [
        json!({"location": "  Shelf B ", "notes": " Slightly \n damp "}),
        json!({"notes": "x"}),
        json!({"spool_price_minor": 1999}),
        json!({}),
        json!({"spool_price_minor": 0, "location": "   "}),
        json!({"location": "é".repeat(100), "notes": "n".repeat(2000)}),
        json!({"location": null, "notes": "", "spool_price_minor": null}),
    ] {
        let answer = shelf.patch(&spool(1), body.clone()).await;
        said += &told(&body, &answer);
        said += &shelf.stored(&["spool"]).await;
        said += "\n";
    }

    assert_snapshot!(said);
}

#[tokio::test]
async fn what_is_wrong_with_an_edit_is_told() {
    let shelf = with_spool().await;
    let before = shelf.stored(&["spool"]).await;
    let mut said = String::new();

    for body in [
        json!({"location": "x".repeat(101)}),
        // The limit is before it is trimmed.
        json!({"location": " ".repeat(101)}),
        json!({"notes": "x".repeat(2001)}),
        json!({"location": 5, "notes": []}),
        json!({"state": "empty"}),
        json!({"spool_price_minor": -1}),
        json!({"spool_price_minor": 10_000_001}),
        json!({"spool_price_minor": 19.99}),
        json!({"spool_price_minor": "1999"}),
        json!({"net_weight_g": "heavy", "grams_left_g": 1.5}),
        json!({"net_weight_g": true}),
        json!([]),
        json!("text"),
    ] {
        let answer = shelf
            .by(&shelf.admin, Method::PATCH, &spool(1), body.clone())
            .await;
        said += &told(&body, &answer);
    }
    for path in [spool(99), format!("{SPOOLS}/x"), format!("{SPOOLS}/0")] {
        said += &told(&path, &shelf.patch(&path, json!({})).await);
    }

    assert_snapshot!(said);
    assert_eq!(shelf.stored(&["spool"]).await, before);
}

// --- Grams -------------------------------------------------------------------------------------

/// They change in place: there is no event, and nothing to undo.
#[tokio::test]
async fn an_admin_edits_net_weight_and_grams_left() {
    let shelf = with_spool().await;
    let events = shelf.stored(&["event"]).await;
    let mut said = String::new();

    for body in [
        json!({"net_weight_g": 750, "grams_left_g": 400}),
        json!({"grams_left_g": 0}),
        json!({"grams_left_g": 750}),
        json!({"net_weight_g": 1, "grams_left_g": 1}),
        json!({"net_weight_g": 10_000}),
        // Numbers as pydantic takes them.
        json!({"net_weight_g": "900", "grams_left_g": 450.0}),
        json!({"net_weight_g": " 9_00 ", "grams_left_g": "+45"}),
        // Refused.
        json!({"net_weight_g": 0}),
        json!({"net_weight_g": 10_001}),
        json!({"net_weight_g": -5, "grams_left_g": -1}),
        json!({"net_weight_g": null}),
        json!({"grams_left_g": -1}),
        json!({"grams_left_g": 901}),
        json!({"net_weight_g": 44}),
        json!({"net_weight_g": 1500, "grams_left_g": 1501}),
        json!({"net_weight_g": 5, "grams_left_g": null, "location": "Shelf"}),
        json!({"net_weight_g": 9_000_000_000_000_000_000_i64}),
        json!({"net_weight_g": 18_446_744_073_709_551_615_u64}),
    ] {
        let answer = shelf
            .by(&shelf.admin, Method::PATCH, &spool(1), body.clone())
            .await;
        let now = "SELECT net_weight_g || ', ' || grams_left_g || ', ' || (location IS NULL)
                   FROM spool";
        let now = shelf.server.value(now).await.unwrap();
        let refusal = if answer.status == 200 {
            String::new()
        } else {
            answer.text.clone()
        };
        said += &format!("{body}\n{} {refusal} -> {now}\n\n", answer.status);
    }

    assert_snapshot!(said);
    assert_eq!(shelf.stored(&["event"]).await, events);
}

#[tokio::test]
async fn grams_of_a_spool_without_a_net_weight() {
    let shelf = with_spool().await;
    let unknown = "UPDATE spool SET net_weight_g = NULL, grams_left_g = NULL";
    shelf.server.sql(unknown).await;
    let by_admin = |body| shelf.by(&shelf.admin, Method::PATCH, "/api/v1/spools/1", body);

    let left = by_admin(json!({"grams_left_g": 5})).await;
    let net = by_admin(json!({"net_weight_g": 500})).await;

    assert_eq!((left.status, net.status), (422, 200));
    assert_snapshot!(left.text, @r#"{"detail":{"problems":{"net_weight_g":"Net weight must be 1 to 10,000 g."}}}"#);
    assert_eq!(net.json()["grams_left_g"], Value::Null);
}

/// Whether or not there is such a spool.
#[tokio::test]
async fn only_admins_edit_grams() {
    let shelf = with_spool().await;
    let token = shelf.server.machine_token("editor").await;
    let refusal = (
        403,
        "only Admins can edit net weight and grams left".to_owned(),
    );

    for body in [
        json!({"net_weight_g": 750}),
        json!({"grams_left_g": null}),
        json!({"grams_left_g": 5, "location": "Shelf"}),
    ] {
        let session = shelf.patch(&spool(1), body.clone()).await;
        let request = shelf.server.request(Method::PATCH, &spool(99));
        let token = send(request.bearer_auth(&token).json(&body)).await;
        assert_eq!(
            (refused(&session), refused(&token)),
            (refusal.clone(), refusal.clone())
        );
    }

    assert_eq!(shelf.spool(1).await["location"], Value::Null);
    let request = shelf.server.request(Method::PATCH, &spool(1));
    let grams = json!({"grams_left_g": 5});
    let answer = send(request.bearer_auth(ADMIN_TOKEN).json(&grams)).await;
    assert_eq!(answer.json()["grams_left_g"], 5);
}

/// An open spool in the AMS with a hold: the detail that comes back is the one that is read.
#[tokio::test]
async fn an_edit_answers_with_the_spool_as_it_is_read() {
    let shelf = Shelf::on(support::server::Server::start()).await;
    shelf.server.sql(include_str!("seeds/stock.sql")).await;
    let ids = "SELECT group_concat(id) FROM spool";
    let ids = shelf.server.value(ids).await.unwrap();

    for id in ids.split(',') {
        let path = format!("{SPOOLS}/{id}");
        let edited = done(shelf.patch(&path, json!({"location": "Shelf"})).await);
        assert_eq!(edited, shelf.spool(id).await);
        assert_eq!(edited["location"], "Shelf");
    }
}

// --- Moving several ----------------------------------------------------------------------------

#[tokio::test]
async fn several_spools_move_at_once_or_not_at_all() {
    let shelf = with_spool().await;
    for number in 2..5 {
        let fields = json!({"scanned_at": T0});
        let tag = same_tag(number, "FF0000FF");
        shelf.scan_with(&tag, "opened", fields).await;
    }
    let mut said = String::new();

    for body in [
        json!({"spool_ids": [3, 1, 3], "location": " Dry box "}),
        json!({"spool_ids": [99, 2, 98, 99], "location": "Nowhere"}),
        json!({"spool_ids": ["1"], "location": ""}),
        json!({"spool_ids": [3]}),
        json!({"spool_ids": []}),
        json!({"spool_ids": vec![1; 501]}),
        json!({"spool_ids": vec![1; 500], "location": "Shelf"}),
        json!({"spool_ids": [1, "x", 2.5, null]}),
        json!({"spool_ids": 1}),
        json!({"location": "Shelf", "notes": "x"}),
    ] {
        said += &told(&body, &shelf.patch(SPOOLS, body.clone()).await);
        let at = "SELECT group_concat(id || ': ' || coalesce(location, '-'), ', ') FROM spool";
        said += &format!("{}\n\n", shelf.server.value(at).await.unwrap());
    }

    assert_snapshot!(said);
}

// --- Actions by hand ---------------------------------------------------------------------------

/// The state rules are the scanner's, except that a reopened spool is a correction.
#[tokio::test]
async fn an_action_by_hand_follows_the_state_rules() {
    let shelf = with_spool().await;
    let path = format!("{}/events", spool(1));
    let mut said = String::new();

    for body in [
        json!({"action": "opened", "occurred_at": "2026-11-02T09:00:00+01:00"}),
        json!({"action": "opened", "occurred_at": "2026-11-03T09:00:00Z"}),
        json!({"action": "received", "occurred_at": "2026-11-04T09:00:00Z"}),
        json!({"action": "empty", "occurred_at": "2026-11-05T09:00:00Z"}),
        json!({"action": "empty", "occurred_at": "2026-11-06T09:00:00Z"}),
        json!({"action": "opened", "occurred_at": "2026-11-07T09:00:00Z"}),
        // Before everything else.
        json!({"action": "empty", "occurred_at": "2026-10-01T09:00:00Z"}),
        json!({"action": "empty", "occurred_at": null}),
    ] {
        let answer = shelf.post(&path, body.clone()).await;
        said += &told(&body, &answer);
    }

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&["spool", "event"]).await);
}

#[tokio::test]
async fn what_is_wrong_with_an_action_is_told() {
    let shelf = with_spool().await;
    let path = format!("{}/events", spool(1));
    let later = async |offset: &str| {
        let time = format!("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '{offset}')");
        shelf.server.value(&time).await.unwrap()
    };
    let mut said = String::new();

    for body in [
        json!({}),
        json!({"action": "lookup"}),
        json!({"action": null, "occurred_at": "2026-11-07T09:00:00", "by": "me"}),
        json!({"action": "opened", "occurred_at": "soon"}),
    ] {
        said += &told(&body, &shelf.post(&path, body.clone()).await);
    }
    let missing = format!("{}/events", spool(99));
    let too_late = json!({"action": "opened", "occurred_at": later("6 minutes").await});
    // The spool is looked for first.
    said += &told("no spool", &shelf.post(&missing, too_late.clone()).await);
    said += &told("in 6 minutes", &shelf.post(&path, too_late).await);
    assert_snapshot!(said);
    assert_eq!(shelf.server.count("SELECT count(*) FROM event").await, 1);

    // A phone's clock may be a little fast.
    let soon = json!({"action": "opened", "occurred_at": later("4 minutes").await});
    assert_eq!(shelf.post(&path, soon).await.status, 200);
}

/// The event says who did it.
#[tokio::test]
async fn an_action_records_who_did_it() {
    let shelf = with_spool().await;
    let token = shelf.server.machine_token("editor").await;
    let path = format!("{}/events", spool(1));
    let body = json!({"action": "opened", "occurred_at": "2026-11-02T09:00:00Z"});
    let mut said = String::new();

    said += &told("a user", &shelf.post(&path, body.clone()).await);
    for (who, token) in [("a token", token.as_str()), ("ADMIN_TOKEN", ADMIN_TOKEN)] {
        let request = shelf.server.request(Method::POST, &path);
        let answer = send(request.bearer_auth(token).json(&body)).await;
        said += &told(who, &answer);
    }
    let added = shelf.server.request(Method::POST, SPOOLS);
    let added = added.bearer_auth(&token).json(&json!({"product_id": 1}));
    done(send(added).await);

    let events = "SELECT group_concat(source || ' ' || coalesce(user_id, '-') || ' '
                                      || coalesce(machine_token_id, '-'), ', ') FROM event";
    said += &shelf.server.value(events).await.unwrap();
    assert_snapshot!(said);
}

/// A token that reopens a spool corrects it, as a person does. The AMS and a scanner don't.
#[tokio::test]
async fn a_spool_reopened_by_hand_is_not_flagged() {
    let shelf = with_spool().await;
    shelf.scan(&same_tag(1, "000000FF"), "empty").await;
    let token = shelf.server.machine_token("editor").await;
    let path = format!("{}/events", spool(1));

    let request = shelf.server.request(Method::POST, &path);
    let answer = send(
        request
            .bearer_auth(token)
            .json(&json!({"action": "opened"})),
    )
    .await;

    let answer = answer.json();
    assert_eq!(answer["outcome"], "applied");
    assert_eq!(answer["spool"]["state"], "open");
    assert_eq!(answer["spool"]["emptied_at"], Value::Null);
}

// --- Adding a spool ----------------------------------------------------------------------------

#[tokio::test]
async fn a_spool_added_by_hand_is_received() {
    let shelf = Shelf::new().await;
    shelf.product_made("Black TPU", "TPU", "000000FF").await;
    let mut said = String::new();

    for body in [
        json!({"product_id": 1, "received_at": "2026-11-01T10:00:00+01:00",
               "location": " Shelf ", "notes": " "}),
        json!({"product_id": "1"}),
        json!({"product_id": 1.0, "received_at": null, "location": null, "notes": "Damp"}),
        // Refused.
        json!({"product_id": 99, "received_at": "2099-01-01T00:00:00Z"}),
        json!({"product_id": 1, "received_at": "2099-01-01T00:00:00Z"}),
        json!({"product_id": null, "received_at": "2026-11-01T10:00:00", "state": "open"}),
        json!({}),
    ] {
        said += &told(&body, &shelf.post(SPOOLS, body.clone()).await);
    }

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&["spool", "event"]).await);
}

/// It is assumed to hold what a roll of its catalog color holds, or 1000 g.
#[rstest]
#[case::no_color(None, 1000)]
#[case::two_weights(Some("red"), 1000)]
// Python rounds half to even, so 499.5 g is 500 g.
#[case::one_weight(Some("jade"), 500)]
#[case::a_color_that_moved(Some("old-black"), 1000)]
#[tokio::test]
async fn a_spool_added_by_hand_is_assumed_to_be_full(
    #[case] color: Option<&str>,
    #[case] net: i64,
) {
    let shelf = Shelf::with_catalog().await;
    let product = shelf.product_made("Roll", "PLA", "000000FF").await;
    if let Some(color) = color {
        let link = format!("UPDATE product SET catalog_manual_uuid = '{color}'");
        shelf.server.sql(&link).await;
    }

    let id = shelf.spool_added(product).await;

    let spool = shelf.spool(id).await;
    assert_eq!(
        (&spool["net_weight_g"], &spool["grams_left_g"]),
        (&json!(net), &json!(net))
    );
}

/// A size of half a gram: to the even number.
#[tokio::test]
async fn a_size_s_weight_is_rounded_as_python_does() {
    let shelf = Shelf::with_catalog().await;
    let product = shelf.product_made("Roll", "PLA", "000000FF").await;
    let link = "UPDATE product SET catalog_manual_uuid = 'jade'";
    shelf.server.sql(link).await;
    let mut nets = Vec::new();

    for weight in ["250.5", "251.5", "0.4", "1000.4999"] {
        let size = format!(
            "UPDATE catalog_size SET filament_weight = {weight} WHERE variant_uuid = 'jade'"
        );
        shelf.server.sql(&size).await;
        let id = shelf.spool_added(product).await;
        nets.push(shelf.spool(id).await["net_weight_g"].as_i64().unwrap());
    }

    assert_eq!(nets, [250, 252, 0, 1000]);
}

/// A sealed spool has the product's default price, unless it has its own, also 0.
#[tokio::test]
async fn a_spool_s_own_price_wins_over_its_product_s() {
    let shelf = with_spool().await;
    let product = format!("{PRODUCTS}/1");
    done(
        shelf
            .patch(&product, json!({"default_price_minor": 1999}))
            .await,
    );
    let price = async || shelf.spool(1).await["price_minor"].clone();

    assert_eq!(price().await, 1999);
    for (own, shown) in [(json!(1450), 1450), (json!(0), 0), (json!(null), 1999)] {
        let own = json!({"spool_price_minor": own});
        let edited = done(shelf.patch(&spool(1), own).await);
        assert_eq!(edited["price_minor"], shown);
        assert_eq!(price().await, shown);
    }
}

/// What a scan of the tag finds afterwards.
#[tokio::test]
async fn a_spool_added_by_hand_keeps_its_place_and_notes_when_it_is_scanned() {
    let shelf = with_spool().await;
    let body = json!({"product_id": 1, "location": "Shelf", "notes": "Damp"});
    let added = done(shelf.post(SPOOLS, body).await);

    let tag = SyntheticTag::default();
    let scanned = shelf.scan(&tag, "opened").await;

    assert_eq!(scanned["spool"]["id"], added["id"]);
    let spool = shelf.spool(&added["id"]).await;
    assert_eq!(
        (&spool["location"], &spool["notes"]),
        (&json!("Shelf"), &json!("Damp"))
    );
}
