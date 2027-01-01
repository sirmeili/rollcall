//! The shopping list: what is on it and why, and what people change on it. Suggestions are in
//! `tests/suggestions.rs`, and what a scan or a new catalog does to it in `tests/scans.rs`,
//! `tests/duplicates.rs` and `tests/catalog_links.rs`.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::program::ADMIN_TOKEN;
use support::shelf::{PRODUCTS, Shelf, done, told};

const LIST: &str = "/api/v1/shopping-list";
const HAND: &str = "/api/v1/shopping-list/hand-reasons";
const TABLES: [&str; 4] = [
    "shopping_list_item",
    "shopping_hand_reason",
    "shopping_history",
    "shopping_suggestion",
];

fn item_path(product: i64, action: &str) -> String {
    format!("{LIST}/items/{product}/{action}")
}

/// The list in short: each item on a line, with its reasons and history below it.
fn brief(list: &Value) -> String {
    let mut text = String::new();
    for line in list["lines"].as_array().unwrap() {
        text += &format!("{} ({})\n", line["name"].as_str().unwrap(), line["to_buy"]);
        text += &items(&line["items"]);
    }
    for (name, heading) in [
        ("not_in_catalog", "Not in the catalog"),
        ("dismissed", "Dismissed"),
    ] {
        if list[name] != json!([]) {
            text += &format!("{heading}\n{}", items(&list[name]));
        }
    }
    if text.is_empty() {
        "empty\n".to_owned()
    } else {
        text
    }
}

fn items(items: &Value) -> String {
    let mut text = String::new();
    for item in items.as_array().unwrap() {
        text += &format!(
            "  {}: buy {} of {}, {} on order, {} g {}",
            item["product"]["display_name"].as_str().unwrap(),
            item["to_buy"],
            item["need"],
            item["on_order"],
            item["size"]["grams"],
            item["size"]["source"].as_str().unwrap(),
        );
        if item["dismissed_need"] != Value::Null {
            let new = &item["new_since_dismissal"];
            text += &format!(", dismissed at {}, {new} new", item["dismissed_need"]);
        }
        text.push('\n');
        for reason in item["reasons"].as_array().unwrap() {
            text += &format!("    {}\n", without_time(reason));
        }
        for entry in item["shopping_history"].as_array().unwrap() {
            text += &format!("    - {}\n", without_time(entry));
        }
    }
    text
}

fn without_time(record: &Value) -> String {
    let mut record = record.as_object().unwrap().clone();
    record.shift_remove("at");
    serde_json::to_string(&record).unwrap()
}

/// The answer to a change, which is the whole list as it is now.
async fn changed(shelf: &Shelf, method: Method, path: &str, body: Value) -> Value {
    let list = done(shelf.by(&shelf.editor, method, path, body).await);
    assert_eq!(list, shelf.read(LIST).await);
    list
}

async fn post(shelf: &Shelf, path: &str, body: Value) -> Value {
    changed(shelf, Method::POST, path, body).await
}

async fn put(shelf: &Shelf, path: &str, body: Value) -> Value {
    changed(shelf, Method::PUT, path, body).await
}

/// A product that is on the list because it is low: it has none of `threshold`.
async fn low(shelf: &Shelf, name: &str, threshold: i64) -> i64 {
    let product = shelf.product_made(name, "PLA", "123456FF").await;
    set_threshold(shelf, product, threshold).await;
    product
}

async fn set_threshold(shelf: &Shelf, product: i64, threshold: i64) {
    let path = format!("{PRODUCTS}/{product}");
    let threshold = json!({"low_stock_threshold": threshold});
    done(shelf.patch(&path, threshold).await);
}

async fn link(shelf: &Shelf, product: i64, color: &str) {
    let path = format!("{PRODUCTS}/{product}");
    done(shelf.patch(&path, json!({"catalog_color": color})).await);
}

/// The hand reasons' IDs, the oldest first.
async fn hand_reasons(shelf: &Shelf) -> Vec<i64> {
    let ids = "SELECT coalesce(group_concat(id, ' '), '') FROM shopping_hand_reason";
    let ids = shelf.server.value(ids).await.unwrap();
    ids.split_whitespace()
        .map(|id| id.parse().unwrap())
        .collect()
}

// --- What is on it -----------------------------------------------------------------------------

#[tokio::test]
async fn a_new_list_is_empty() {
    let shelf = Shelf::new().await;

    assert_json_snapshot!(shelf.read(LIST).await);
}

/// Every field, and as it is stored.
#[tokio::test]
async fn an_item_has_its_product_reasons_and_history() {
    let shelf = Shelf::with_catalog().await;
    done(
        shelf
            .post(HAND, json!({"catalog_color": "black", "spools": 2}))
            .await,
    );
    let values = json!({"values": {"store_address": "https://eu.store.bambulab.com"}});
    let path = "/api/v1/settings/catalog";
    done(shelf.by(&shelf.admin, Method::PUT, path, values).await);

    let answer = shelf
        .post(HAND, json!({"product_id": 1, "spools": 1}))
        .await;

    let times = ["at", "linked_at", "created_at"];
    assert_json_snapshot!(answer.json_without(&times));
    assert_snapshot!(shelf.stored(&TABLES).await);
    assert_snapshot!(shelf.stored(&["product"]).await);
}

/// Enough to have more than the threshold sealed. An open spool doesn't count.
#[tokio::test]
async fn low_products_are_listed_by_line_and_name() {
    let shelf = Shelf::with_catalog().await;
    for (name, threshold, sealed, color) in [
        ("zinc", 1, 0, None),
        ("Amber", 3, 2, None),
        ("Off", 0, 0, None),
        ("Enough", 1, 2, None),
        ("Just low", 2, 2, None),
        ("jade", 1, 0, Some("jade")),
        ("Black", 1, 1, Some("black")),
        ("Cream", 4, 0, Some("cream")),
    ] {
        let product = low(&shelf, name, threshold).await;
        for _ in 0..sealed {
            shelf.spool_added(product).await;
        }
        if let Some(color) = color {
            link(&shelf, product, color).await;
        }
    }
    let gone = low(&shelf, "Gone from the catalog", 1).await;
    link(&shelf, gone, "red").await;
    let sql = "DELETE FROM catalog_size WHERE variant_uuid = 'red';
               DELETE FROM catalog_variant WHERE uuid = 'red';
               UPDATE catalog_filament SET name = 'aPETG' WHERE uuid = 'petg-hf'";
    shelf.server.sql(sql).await;
    let opened = shelf.spool_added(gone).await;
    let path = format!("/api/v1/spools/{opened}/events");
    done(shelf.post(&path, json!({"action": "opened"})).await);

    assert_snapshot!(brief(&shelf.read(LIST).await));
}

/// Its color's 1000 g, or else the smallest size. The last spool that was received counts more,
/// and what a person chose the most.
#[tokio::test]
async fn an_item_s_size() {
    let shelf = Shelf::with_catalog().await;
    let mut said = String::new();
    let product = low(&shelf, "Black", 9).await;
    link(&shelf, product, "black").await;
    let shown = async |what: &str| {
        let list = shelf.read(LIST).await;
        let size = &list["lines"][0]["items"][0]["size"];
        format!("{what}: {} g, {}\n", size["grams"], size["source"])
    };
    for weights in [
        "250, 1000, 3000",
        "3000",
        "3000, 750, 500",
        "500.5",
        "501.5",
        "750.6",
        "",
    ] {
        shelf.server.sql("DELETE FROM catalog_size").await;
        for weight in weights.split(", ").filter(|weight| !weight.is_empty()) {
            shelf
                .server
                .sql(&format!(
                    "INSERT INTO catalog_size (uuid, variant_uuid, filament_weight, refill,
                                               discontinued, purchase_links, moved_from)
                     VALUES ('{weight}', 'black', {weight}, 0, 0, '[]', '[]')"
                ))
                .await;
        }
        said += &shown(&format!("sizes of {weights}")).await;
    }
    for (what, received, grams) in [
        ("received", "'2026-11-01 08:00:00.000000'", "750"),
        ("earlier", "'2026-10-01 08:00:00.000000'", "250"),
        ("without a weight", "'2026-11-02 08:00:00.000000'", "NULL"),
        ("never received", "NULL", "3000"),
        ("at the same time", "'2026-11-01 08:00:00.000000'", "800"),
    ] {
        shelf
            .server
            .sql(&format!(
                "INSERT INTO spool (product_id, state, received_at, net_weight_g, created_at)
                 VALUES ({product}, 'empty', {received}, {grams}, '2026-11-01 08:00:00.000000')"
            ))
            .await;
        said += &shown(what).await;
    }
    put(
        &shelf,
        &item_path(product, "size"),
        json!({"size_g": 10000}),
    )
    .await;
    said += &shown("chosen").await;
    put(&shelf, &item_path(product, "size"), json!({"size_g": 1})).await;
    said += &shown("chosen again").await;

    assert_snapshot!(said);
}

// --- Print requests ----------------------------------------------------------------------------

/// Requests that wait for filament: `(id, requester, status, priority, choices)`, and each choice
/// is `(product, color, grams)`, as SQL.
type Request<'a> = (
    i64,
    &'a str,
    &'a str,
    &'a str,
    &'a [(&'a str, &'a str, &'a str)],
);

async fn add_requests(shelf: &Shelf, requests: &[Request<'_>]) {
    for (id, requester, status, priority, choices) in requests {
        let mut sql = format!(
            "INSERT INTO print_request (id, requester_id, title, notes, quantity, priority,
                                        status, created_at, updated_at)
             VALUES ({id}, (SELECT id FROM user WHERE username = '{requester}'), 'Lamp {id}', '',
                     1, '{priority}', '{status}', '2026-11-01 08:00:00.000000',
                     '2026-11-01 08:00:00.000000');"
        );
        for (position, (product, color, grams)) in choices.iter().enumerate() {
            sql += &format!(
                "INSERT INTO filament_choice (id, request_id, position, product_id, catalog_uuid,
                                              note, grams)
                 VALUES ({id} * 10 + {position}, {id}, {position}, {product}, {color}, '',
                         {grams});"
            );
        }
        shelf.server.sql(&sql).await;
    }
}

/// The grams that a product's requests are short of are added up, and then rounded up to spools
/// of the item's size.
#[tokio::test]
async fn requests_that_are_short_of_filament_are_reasons() {
    let shelf = Shelf::with_catalog().await;
    shelf.server.session("viewer").await;
    let black = low(&shelf, "Black", 1).await;
    let jade = shelf.product_made("Jade", "PLA", "FFFFFFFF").await;
    link(&shelf, jade, "jade").await;
    let merged = "UPDATE catalog_variant SET moved_from = '[\"old-jade\"]' WHERE uuid = 'jade'";
    shelf.server.sql(merged).await;
    let of_black = |grams| ("1", "NULL", grams);
    add_requests(
        &shelf,
        &[
            (
                1,
                "viewer",
                "waiting_on_filament",
                "no_rush",
                &[of_black("600"), ("NULL", "'jade'", "100"), of_black("50")],
            ),
            (2, "viewer", "approved", "urgent", &[of_black("600")]),
            (
                3,
                "viewer",
                "queued",
                "normal",
                &[("NULL", "'old-jade'", "499")],
            ),
            // Not held yet, not any more, or of nothing that can be bought.
            (4, "viewer", "submitted", "normal", &[of_black("600")]),
            (5, "viewer", "cancelled", "normal", &[of_black("600")]),
            (6, "viewer", "printing", "normal", &[of_black("600")]),
            (
                7,
                "viewer",
                "waiting_on_filament",
                "normal",
                &[
                    ("NULL", "'red'", "600"),
                    ("NULL", "'gone'", "600"),
                    ("1", "NULL", "NULL"),
                ],
            ),
        ],
    )
    .await;
    let mut said = brief(&shelf.read(LIST).await);

    // The size changes only what the requests need.
    done(
        shelf
            .post(HAND, json!({"product_id": black, "spools": 2}))
            .await,
    );
    let size = json!({"size_g": 700});
    let list = put(&shelf, &item_path(black, "size"), size).await;
    said += "->\n";
    said += &brief(&list);

    assert_snapshot!(said);
}

/// What a request already holds, or its print jobs used, isn't short.
#[tokio::test]
async fn what_a_request_holds_is_not_bought() {
    let shelf = Shelf::new().await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;
    let spool = shelf.spool_added(black).await;
    let choices = [("1", "NULL", "1500")];
    let waiting =
        |id, priority| -> Request<'_> { (id, "editor", "waiting_on_filament", priority, &choices) };
    add_requests(&shelf, &[waiting(1, "normal"), waiting(2, "urgent")]).await;
    // More is held than is left, and the more urgent one gets it.
    shelf
        .server
        .sql(&format!(
            "INSERT INTO spool_hold (spool_id, grams, holder_type, holder_id, created_at)
             VALUES ({spool}, 800, 'filament_choice', 10, '2026-11-01 08:00:00.000000'),
                    ({spool}, 700, 'filament_choice', 20, '2026-11-01 08:00:00.000000')"
        ))
        .await;

    assert_snapshot!(brief(&shelf.read(LIST).await));
}

/// A request is named for its requester, and for who may see every request.
#[tokio::test]
async fn who_sees_which_request_it_is() {
    let shelf = Shelf::new().await;
    shelf.product_made("Black", "PLA", "000000FF").await;
    let viewer = shelf.server.session("viewer").await;
    let choices = [("1", "NULL", "300")];
    add_requests(
        &shelf,
        &[
            (1, "viewer", "waiting_on_filament", "normal", &choices),
            (2, "editor", "waiting_on_filament", "normal", &choices),
        ],
    )
    .await;
    let mut said = String::new();
    let mut tell = |who: &str, answer: &Answer| {
        assert_eq!(answer.status, 200, "{who}: {}", answer.text);
        let reasons = &answer.json()["not_in_catalog"][0]["reasons"];
        said += &format!("{who}: {reasons}\n");
    };

    for (who, session) in [
        ("viewer", &viewer),
        ("editor", &shelf.editor),
        ("admin", &shelf.admin),
    ] {
        let request = shelf.server.get(LIST).header("Cookie", cookie(session));
        tell(who, &send(request).await);
        // In the answer to a change too, whoever may make it.
        if who != "viewer" {
            let path = item_path(1, "on-order");
            let body = json!({"on_order": 1});
            tell(who, &shelf.by(session, Method::PUT, &path, body).await);
        }
    }
    let suggest = json!({"product_id": 1, "spools": 1});
    let path = format!("{LIST}/suggestions");
    let answer = shelf.by(&viewer, Method::POST, &path, suggest).await;
    tell("viewer suggests", &answer);
    for role in ["viewer", "editor", "admin"] {
        let token = shelf.server.machine_token(role).await;
        let request = shelf.server.get(LIST).bearer_auth(token);
        tell(&format!("{role} token"), &send(request).await);
    }
    let request = shelf.server.get(LIST).bearer_auth(ADMIN_TOKEN);
    tell("ADMIN_TOKEN", &send(request).await);

    assert_snapshot!(said);
}

// --- By hand -----------------------------------------------------------------------------------

/// A product has one item, with a reason for each time that it was added.
#[tokio::test]
async fn spools_are_added_and_removed_by_hand() {
    let shelf = Shelf::new().await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;
    let add = |spools| json!({"product_id": black, "spools": spools});
    let mut said = brief(&post(&shelf, HAND, add(2)).await);
    said += &brief(&post(&shelf, HAND, add(999)).await);
    let reasons = hand_reasons(&shelf).await;

    let first = format!("{HAND}/{}", reasons[0]);
    let list = changed(&shelf, Method::DELETE, &first, json!({})).await;
    said += &brief(&list);
    said += &shelf.stored(&TABLES).await;
    let again = shelf
        .by(&shelf.editor, Method::DELETE, &first, json!({}))
        .await;
    said += &told("again", &again);
    let second = format!("{HAND}/{}", reasons[1]);
    let list = changed(&shelf, Method::DELETE, &second, json!({})).await;
    said += &brief(&list);

    assert_snapshot!(said);
}

/// The product that is linked to a color is used, or else one is made for it.
#[tokio::test]
async fn a_catalog_color_is_added_by_hand() {
    let shelf = Shelf::with_catalog().await;
    let mine = shelf.product_made("Mine", "PLA", "FFFFFFFF").await;
    link(&shelf, mine, "jade").await;
    let sql = "UPDATE catalog_variant SET moved_from = '[\"old-cream\"]' WHERE uuid = 'cream';
               UPDATE catalog_variant SET color_hex = 'c12e1f', name = printf('%.98c', 'x')
               WHERE uuid = 'red'";
    shelf.server.sql(sql).await;
    let mut said = String::new();
    for color in ["jade", "cream", "old-cream", "red", "whisper", "whisper"] {
        let body = json!({"catalog_color": color, "spools": 1});
        said += &format!("{color}\n{}", brief(&post(&shelf, HAND, body).await));
    }
    for color in ["gone", "", "old-black"] {
        let body = json!({"catalog_color": color, "spools": 1});
        said += &told(color, &shelf.post(HAND, body).await);
    }

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&["product"]).await);
}

// --- On order ----------------------------------------------------------------------------------

#[tokio::test]
async fn what_is_on_order_is_not_bought_again() {
    let shelf = Shelf::new().await;
    let black = low(&shelf, "Black", 2).await;
    let (ordered, on_order) = (item_path(black, "ordered"), item_path(black, "on-order"));
    let mut said = String::new();

    said += &brief(&post(&shelf, &ordered, json!({"spools": 1})).await);
    said += &brief(&post(&shelf, &ordered, json!({"spools": 3})).await);
    // One arrives.
    shelf.spool_added(black).await;
    said += &brief(&shelf.read(LIST).await);
    said += &brief(&put(&shelf, &on_order, json!({"on_order": 999})).await);
    // It needs none, but some are coming.
    set_threshold(&shelf, black, 0).await;
    said += &brief(&shelf.read(LIST).await);
    said += &brief(&put(&shelf, &on_order, json!({"on_order": 0})).await);

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&TABLES).await);
}

// --- Dismissing --------------------------------------------------------------------------------

/// It is hidden while it needs no more than when it was dismissed.
#[tokio::test]
async fn a_dismissed_item_is_hidden_until_it_needs_more() {
    let shelf = Shelf::new().await;
    let black = low(&shelf, "Black", 2).await;
    let other = low(&shelf, "Other", 1).await;
    let by_hand = |product, spools| json!({"product_id": product, "spools": spools});
    done(shelf.post(HAND, by_hand(black, 1)).await);
    done(shelf.post(HAND, by_hand(other, 1)).await);
    let ordered = json!({"spools": 1});
    done(shelf.post(&item_path(black, "ordered"), ordered).await);
    let mut said = String::new();
    let dismiss = item_path(black, "dismiss");

    said += &format!(
        "dismissed\n{}",
        brief(&post(&shelf, &dismiss, json!({})).await)
    );
    said += &shelf.stored(&TABLES).await;
    said += &told("again", &shelf.post(&dismiss, json!({})).await);
    for threshold in [1, 3, 5, 4] {
        set_threshold(&shelf, black, threshold).await;
        said += &format!("threshold {threshold}\n{}", brief(&shelf.read(LIST).await));
    }
    let back = item_path(black, "bring-back");
    said += &format!("back\n{}", brief(&post(&shelf, &back, json!({})).await));
    said += &told("again", &shelf.post(&back, json!({})).await);

    assert_snapshot!(said);
}

/// It needs nothing any more, so the next time that it does is new.
#[tokio::test]
async fn a_dismissal_ends_when_nothing_is_needed() {
    let shelf = Shelf::new().await;
    let mut said = String::new();
    for what in ["read", "another change", "still on order"] {
        let black = low(&shelf, what, 2).await;
        if what == "still on order" {
            let ordered = json!({"spools": 1});
            done(shelf.post(&item_path(black, "ordered"), ordered).await);
        }
        done(shelf.post(&item_path(black, "dismiss"), json!({})).await);
        set_threshold(&shelf, black, 0).await;
        if what == "another change" {
            let other = low(&shelf, "Other", 0).await;
            let size = json!({"size_g": 500});
            done(shelf.put(&item_path(other, "size"), size).await);
        } else {
            shelf.read(LIST).await;
        }
        set_threshold(&shelf, black, 1).await;
        said += &brief(&shelf.read(LIST).await);
        set_threshold(&shelf, black, 0).await;
        let on_order = json!({"on_order": 0});
        done(shelf.put(&item_path(black, "on-order"), on_order).await);
    }

    assert_snapshot!(said);
}

// --- Who did it --------------------------------------------------------------------------------

/// A token by its name, also once it is revoked. What tokens did before they were recorded is by
/// "a token", as is what ADMIN_TOKEN does. The history shows the last five.
#[tokio::test]
async fn it_says_who_changed_something() {
    let shelf = Shelf::new().await;
    let black = low(&shelf, "Black", 1).await;
    let token = shelf.server.machine_token("editor").await;
    let by_token = async |token: &str, method: Method, path: &str, body: Value| {
        let request = shelf.server.request(method, path).bearer_auth(token);
        done(send(request.json(&body)).await)
    };
    let sql = "INSERT INTO shopping_hand_reason (product_id, spools, at)
               VALUES (1, 7, '2026-10-01 08:00:00.000000');
               INSERT INTO shopping_history (product_id, action, spools, on_order, at)
               VALUES (1, 'added_by_hand', 7, 0, '2026-10-01 08:00:00.000000')";
    shelf.server.sql(sql).await;
    let mut said = String::new();

    let hand = json!({"product_id": black, "spools": 2});
    said += &brief(&by_token(&token, Method::POST, HAND, hand.clone()).await);
    said += &brief(&by_token(ADMIN_TOKEN, Method::POST, HAND, hand).await);
    let reason = format!("{HAND}/{}", hand_reasons(&shelf).await[0]);
    by_token(&token, Method::DELETE, &reason, json!({})).await;
    for (method, action, body) in [
        (Method::POST, "dismiss", json!({})),
        (Method::POST, "bring-back", json!({})),
        (Method::POST, "ordered", json!({"spools": 1})),
        (Method::PUT, "on-order", json!({"on_order": 2})),
        (Method::PUT, "size", json!({"size_g": 500})),
    ] {
        by_token(&token, method, &item_path(black, action), body).await;
    }
    let revoke = "UPDATE machine_token SET revoked_at = '2026-11-01 08:00:00.000000'";
    shelf.server.sql(revoke).await;
    said += &brief(&shelf.read(LIST).await);

    assert_snapshot!(said);
}

// --- What is refused ---------------------------------------------------------------------------

#[tokio::test]
async fn a_change_that_makes_no_sense_is_refused() {
    let shelf = Shelf::with_catalog().await;
    let black = shelf.product_made("Black", "PLA", "000000FF").await;
    let mut said = String::new();
    let long = "x".repeat(37);
    for body in [
        json!({"spools": 1}),
        json!({"product_id": null, "catalog_color": null, "spools": 1}),
        json!({"product_id": black, "catalog_color": "black", "spools": 1}),
        json!({"product_id": black, "catalog_color": "black"}),
        json!({"product_id": black, "catalog_color": "black", "spools": 1, "x": 1}),
        json!({"product_id": 99, "spools": 1}),
        json!({"product_id": -1, "spools": 1}),
        json!({"product_id": 99, "spools": 0}),
        json!({"product_id": "x", "catalog_color": 1, "spools": 1000}),
        json!({"catalog_color": long, "spools": "1.5"}),
        json!({"product_id": black, "spools": null}),
        json!([]),
    ] {
        said += &told(&body, &shelf.post(HAND, body.clone()).await);
    }
    for (method, action, bodies) in [
        (
            Method::POST,
            "ordered",
            vec![
                json!({}),
                json!({"spools": 0}),
                json!({"spools": 1000}),
                json!({"spools": 1, "x": 1}),
            ],
        ),
        (
            Method::PUT,
            "on-order",
            vec![
                json!({}),
                json!({"on_order": -1}),
                json!({"on_order": 1000}),
            ],
        ),
        (
            Method::PUT,
            "size",
            vec![json!({}), json!({"size_g": 0}), json!({"size_g": 10_001})],
        ),
        (Method::POST, "dismiss", vec![json!({})]),
        (Method::POST, "bring-back", vec![json!({}), json!({"x": 1})]),
    ] {
        for body in bodies {
            let path = item_path(black, action);
            let answer = shelf.by(&shelf.editor, method.clone(), &path, body.clone());
            said += &told(format!("{action} {body}"), &answer.await);
        }
        let good = match action {
            "ordered" => json!({"spools": 1}),
            "on-order" => json!({"on_order": 1}),
            "size" => json!({"size_g": 1}),
            _ => json!({}),
        };
        for id in ["99", "x", "1.0"] {
            let path = format!("{LIST}/items/{id}/{action}");
            let answer = shelf.by(&shelf.editor, method.clone(), &path, good.clone());
            said += &told(format!("{action} of {id}"), &answer.await);
        }
        let path = format!("{LIST}/items/x/{action}");
        let answer = shelf.by(&shelf.editor, method.clone(), &path, json!([]));
        said += &told(format!("{action} of x with a list"), &answer.await);
    }
    for id in ["99", "x"] {
        let path = format!("{HAND}/{id}");
        let answer = shelf.by(&shelf.editor, Method::DELETE, &path, json!({}));
        said += &told(format!("remove {id}"), &answer.await);
    }
    // It is on the list, but nothing of it is needed.
    let ordered = json!({"spools": 1});
    done(shelf.post(&item_path(black, "ordered"), ordered).await);
    let answer = shelf.post(&item_path(black, "dismiss"), json!({})).await;
    said += &told("dismiss what is only on order", &answer);

    assert_snapshot!(said);
    assert_snapshot!(shelf.stored(&TABLES).await);
}
