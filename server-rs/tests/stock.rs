//! `GET /api/v1/inventory`, `/products`, `/products/{id}` and `/spools/{id}`: what is on the
//! shelf. The spool list is in spool_list.rs, and who may read is in reading.rs.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::server::Server;

const INVENTORY: &str = "/api/v1/inventory";
const PRODUCTS: &str = "/api/v1/products";
const SPOOLS: &str = "/api/v1/spools";

/// A server with the data in seeds/stock.sql and seeds/lookups.sql, and a token to read it with.
struct Stock {
    server: Server,
    viewer: String,
}

impl Stock {
    async fn new() -> Self {
        let server = Server::start();
        server.sql(include_str!("seeds/stock.sql")).await;
        server.sql(include_str!("seeds/lookups.sql")).await;
        let viewer = server.machine_token("viewer").await;
        Self { server, viewer }
    }

    async fn get(&self, path: &str) -> Answer {
        self.get_as(&self.viewer, path).await
    }

    async fn get_as(&self, token: &str, path: &str) -> Answer {
        send(self.server.get(path).bearer_auth(token)).await
    }

    /// A product as the inventory shows it, and as its own route does: the same.
    async fn product(&self, id: i64) -> Value {
        let alone = self.get(&format!("{PRODUCTS}/{id}")).await;
        assert_eq!(alone.status, 200, "{}", alone.text);
        let alone = alone.json();
        let all = self.get(INVENTORY).await.json();
        let all = all.as_array().unwrap();
        let listed = all.iter().find(|item| item["product"]["id"] == id);
        assert_eq!(listed, Some(&alone));
        alone
    }

    async fn spool(&self, id: i64) -> Value {
        let answer = self.get(&format!("{SPOOLS}/{id}")).await;
        assert_eq!(answer.status, 200, "{}", answer.text);
        answer.json()
    }
}

/// The IDs of the products in the inventory, in order.
fn product_ids(inventory: &Value) -> Vec<i64> {
    let items = inventory.as_array().unwrap().iter();
    items
        .map(|item| item["product"]["id"].as_i64().unwrap())
        .collect()
}

// --- Inventory ---------------------------------------------------------------------------------

#[tokio::test]
async fn the_inventory_shows_each_product_with_its_counts_open_spools_and_grams() {
    let stock = Stock::new().await;

    let answer = stock.get(INVENTORY).await;

    assert_eq!(answer.status, 200);
    assert_json_snapshot!(answer.json());
}

#[tokio::test]
async fn the_inventory_is_filtered_by_type_and_sorted() {
    let stock = Stock::new().await;
    // Two more with one name but for its case, so the older is first; and one low on stock,
    // because none is sealed.
    stock
        .server
        .sql(
            "INSERT INTO product (id, filament_type, color_rgba, display_name,
                                  low_stock_threshold, provisional, created_at)
             VALUES (6, 'ABS', '000000FF', 'zebra', 0, 1, '2026-10-08 08:00:00.000000'),
                    (7, 'ABS', '000000FF', 'Zebra', 1, 1, '2026-10-09 08:00:00.000000')",
        )
        .await;

    for (query, expected) in [
        ("", vec![1, 4, 2, 3, 6, 7, 5]),
        ("?sort=name", vec![1, 4, 2, 3, 6, 7, 5]),
        // Low ones first, each part by name.
        ("?sort=low_stock", vec![1, 7, 4, 2, 3, 6, 5]),
        ("?type=pla", vec![1, 4, 2]),
        ("?type=%20PETG%20", vec![3]),
        ("?type=PL", vec![]),
        // An empty type is none, but spaces are one.
        ("?type=", vec![1, 4, 2, 3, 6, 7, 5]),
        ("?type=%20", vec![]),
        ("?type=pla&sort=low_stock&type=abs", vec![7, 6]),
        ("?Type=pla&limit=1", vec![1, 4, 2, 3, 6, 7, 5]),
    ] {
        let answer = stock.get(&format!("{INVENTORY}{query}")).await;
        assert_eq!(answer.status, 200, "{query}: {}", answer.text);
        assert_eq!(product_ids(&answer.json()), expected, "{query}");
    }
}

#[tokio::test]
async fn the_inventory_says_what_is_wrong_with_each_value() {
    let stock = Stock::new().await;
    let long = "x".repeat(33);
    let mut answers = Vec::new();

    for query in [
        "?sort=price".to_owned(),
        "?sort=".to_owned(),
        "?sort=Name".to_owned(),
        format!("?sort=price&type={long}"),
    ] {
        let answer = stock.get(&format!("{INVENTORY}{query}")).await;
        assert_eq!(answer.status, 422, "{query}");
        answers.push(json!({ "query": query, "answer": answer.json() }));
    }

    assert_json_snapshot!(answers);
}

#[tokio::test]
async fn low_stock_is_sealed_spools_at_or_below_the_threshold() {
    let stock = Stock::new().await;

    // Product 1 has two sealed spools, and product 3 none.
    for (product, threshold, low) in [
        (1, 1, false),
        (1, 2, true),
        (1, 3, true),
        (3, 0, false),
        (3, 1, true),
    ] {
        stock
            .server
            .sql(&format!(
                "UPDATE product SET low_stock_threshold = {threshold} WHERE id = {product}"
            ))
            .await;
        let shown = stock.product(product).await["low_stock"].clone();
        assert_eq!(shown, low, "product {product} at {threshold}");
    }
}

#[tokio::test]
async fn open_spools_are_listed_oldest_first_and_nearly_out_by_the_product_s_cutoff() {
    let stock = Stock::new().await;
    // Three open spools of product 1, whose cutoff is 20 %. Two were opened at the same moment.
    stock
        .server
        .sql(
            "UPDATE spool SET state = 'open', opened_at = '2026-11-02 10:11:12.100000',
                              remaining_pct = 21 WHERE id = 1;
             UPDATE spool SET remaining_pct = 20 WHERE id = 2;
             UPDATE spool SET state = 'open', opened_at = '2026-11-01 10:00:00.000000'
             WHERE id = 7",
        )
        .await;

    let product = stock.product(1).await;

    let expected = json!([
        {"id": 7, "remaining_pct": null, "nearly_out": false},
        {"id": 1, "remaining_pct": 21, "nearly_out": false},
        {"id": 2, "remaining_pct": 20, "nearly_out": true},
    ]);
    assert_eq!(product["open_spools"], expected);
    let counts = json!({"sealed": 0, "open": 3, "empty": 0, "unknown": 0});
    assert_eq!(product["counts"], counts);
}

#[tokio::test]
async fn available_grams_leave_out_what_is_held_and_spools_with_unknown_grams() {
    let stock = Stock::new().await;
    let available = |product: Value| {
        (
            product["available_g"].as_i64().unwrap(),
            product["available_unknown"].as_bool().unwrap(),
        )
    };

    // Spools 1 and 2 are held beyond what is left, and 30 g of spool 7's 1000 g are held.
    assert_eq!(available(stock.product(1).await), (970, false));
    // Its open spool's grams are unknown.
    assert_eq!(available(stock.product(4).await), (0, true));
    // An empty spool has none, whatever it says.
    let changes = "UPDATE spool SET grams_left_g = 100 WHERE id = 3;
                   UPDATE spool SET grams_left_g = NULL WHERE id = 6;
                   UPDATE spool_hold SET released_at = '2026-11-03 09:00:00.000000'";
    stock.server.sql(changes).await;
    assert_eq!(available(stock.product(2).await), (0, false));
    // Unknown grams on a sealed spool are left out without a word.
    assert_eq!(available(stock.product(5).await), (0, false));
    assert_eq!(available(stock.product(1).await), (2120, false));
}

// --- Products ----------------------------------------------------------------------------------

#[tokio::test]
async fn the_products_are_listed_by_name() {
    let stock = Stock::new().await;

    let answer = stock.get(PRODUCTS).await;

    assert_eq!(answer.status, 200);
    assert_json_snapshot!(answer.json());
}

/// The bytes too, with the headers.
#[tokio::test]
async fn a_product_is_shown_as_in_the_inventory() {
    let stock = Stock::new().await;

    assert_snapshot!(stock.get(&format!("{PRODUCTS}/5")).await.summary());
    for id in 1..=5 {
        stock.product(id).await;
    }
}

#[tokio::test]
async fn there_is_nothing_to_show_without_products() {
    let server = Server::start();
    let viewer = server.machine_token("viewer").await;

    for path in [INVENTORY, PRODUCTS] {
        let answer = send(server.get(path).bearer_auth(&viewer)).await;
        assert_eq!((answer.status, answer.text.as_str()), (200, "[]"), "{path}");
    }
}

#[tokio::test]
async fn an_id_that_is_unknown_or_not_a_number_is_refused() {
    let stock = Stock::new().await;

    let product = stock.get(&format!("{PRODUCTS}/99")).await;
    let spool = stock.get(&format!("{SPOOLS}/99")).await;

    assert_snapshot!("no_such_product", product.summary());
    assert_snapshot!("no_such_spool", spool.summary());
    for path in [PRODUCTS, SPOOLS] {
        for (id, status) in [
            ("0", 404),
            ("-1", 404),
            // The other ways to write a whole number.
            ("%205", 200),
            ("+5", 200),
            ("5.0", 200),
            ("5.5", 422),
            ("five", 422),
            ("%20", 422),
            ("caf%C3%A9", 422),
        ] {
            let answer = stock.get(&format!("{path}/{id}")).await;
            assert_eq!(answer.status, status, "{path}/{id}: {}", answer.text);
        }
    }
    let product = stock.get(&format!("{PRODUCTS}/five")).await;
    let spool = stock.get(&format!("{SPOOLS}/five")).await;
    assert_snapshot!("not_a_product_id", product.text);
    assert_snapshot!("not_a_spool_id", spool.text);
    // Someone who may not read isn't told what is wrong with it.
    let nobody = send(stock.server.get(&format!("{PRODUCTS}/five"))).await;
    assert_eq!(nobody.status, 401);
}

// --- A spool -----------------------------------------------------------------------------------

#[tokio::test]
async fn a_spool_is_shown_with_its_tags_events_and_grams_held() {
    let stock = Stock::new().await;
    let editor = stock.server.machine_token("editor").await;
    let mut spools = Vec::new();

    for id in 1..=7 {
        let answer = stock.get_as(&editor, &format!("{SPOOLS}/{id}")).await;
        assert_eq!(answer.status, 200, "{id}: {}", answer.text);
        spools.push(answer.json());
    }

    assert_json_snapshot!(spools);
}

/// What the tag held is written again as it was: its fields in the same order, and its numbers
/// as they were.
#[tokio::test]
async fn a_spool_is_written_as_compact_json() {
    let stock = Stock::new().await;

    assert_snapshot!(stock.get(&format!("{SPOOLS}/2")).await.summary());
}

#[tokio::test]
async fn only_editors_and_admins_see_which_requests_hold_a_spool() {
    let admin = [("ADMIN_TOKEN", "an-admin-token")];
    let server = Server::start_with(&admin);
    server.sql(include_str!("seeds/stock.sql")).await;
    server.sql(include_str!("seeds/lookups.sql")).await;
    let path = format!("{SPOOLS}/1");
    let vase_then_lamp = json!([{"id": 2, "title": "Vase"}, {"id": 1, "title": "Lamp \"shade\""}]);

    for (role, expected) in [
        ("viewer", Value::Null),
        ("editor", vase_then_lamp.clone()),
        ("admin", vase_then_lamp.clone()),
    ] {
        let token = server.machine_token(role).await;
        let session = server.session(role).await;
        let by_token = send(server.get(&path).bearer_auth(token)).await.json();
        let signed_in = server.get(&path).header("Cookie", cookie(&session));
        let signed_in = send(signed_in).await.json();
        assert_eq!(by_token["holding_requests"], expected, "{role}");
        assert_eq!(signed_in, by_token, "{role}");
        assert_eq!(by_token["held_g"], 1100, "{role}");
    }
    let by_admin_token = send(server.get(&path).bearer_auth(admin[0].1)).await;
    assert_eq!(by_admin_token.json()["holding_requests"], vase_then_lamp);
}

#[tokio::test]
async fn a_spool_is_over_held_beyond_its_grams_left_but_not_by_a_request_that_is_printing() {
    let stock = Stock::new().await;

    // Spool 1 is held for 600 g by the vase, which is printing, and for 500 g by the lamp.
    for (change, available, over_held) in [
        ("UPDATE spool SET grams_left_g = 500 WHERE id = 1", 0, false),
        ("UPDATE spool SET grams_left_g = 499 WHERE id = 1", 0, true),
        (
            "UPDATE spool SET grams_left_g = 1000 WHERE id = 1;
             UPDATE print_request SET status = 'queued'",
            0,
            true,
        ),
        (
            "UPDATE spool SET net_weight_g = 2000, grams_left_g = 1101 WHERE id = 1",
            1,
            false,
        ),
        // Unknown, but not all of it is available, so none is.
        (
            "UPDATE spool SET grams_left_g = NULL WHERE id = 1",
            0,
            false,
        ),
        // An empty spool has none left.
        (
            "UPDATE spool SET grams_left_g = 2000, state = 'empty' WHERE id = 1",
            0,
            true,
        ),
    ] {
        stock.server.sql(change).await;
        let spool = stock.spool(1).await;
        assert_eq!(spool["held_g"], 1100, "{change}");
        assert_eq!(spool["available_g"], available, "{change}");
        assert_eq!(spool["over_held"], over_held, "{change}");
    }
    // Unknown, with nothing held.
    assert_eq!(stock.spool(5).await["available_g"], Value::Null);
}

// --- All of them -------------------------------------------------------------------------------

#[rstest]
#[case::inventory(INVENTORY)]
#[case::products(PRODUCTS)]
#[case::product("/api/v1/products/1")]
#[case::spool("/api/v1/spools/1")]
#[tokio::test]
async fn each_is_for_viewers_and_only_read_with_get(#[case] path: &str) {
    let stock = Stock::new().await;
    stock.server.store_device_token("rcd_scanner").await;

    assert_eq!(send(stock.server.get(path)).await.status, 401);
    let scanner = stock.get_as("rcd_scanner", path).await;
    assert_eq!(scanner.status, 403);
    assert_eq!(
        scanner.text,
        r#"{"detail":"scanners cannot use this endpoint"}"#
    );
    for method in [Method::HEAD, Method::PUT, Method::DELETE] {
        let request = stock.server.request(method.clone(), path);
        let answer = send(request.bearer_auth(&stock.viewer)).await;
        assert_eq!(answer.status, 405, "{method}");
        assert_eq!(answer.header("allow"), Some("GET"), "{method}");
    }
}

/// Changing products and spools are other routes, some on the same paths. What they change is
/// read at once.
#[tokio::test]
async fn the_routes_beside_them_still_answer() {
    let stock = Stock::new().await;
    let editor = stock.server.machine_token("editor").await;
    let change = async |method: Method, path: &str, body: Value| {
        let request = stock.server.request(method, path).json(&body);
        let answer = send(request.bearer_auth(&editor)).await;
        assert!(answer.status < 300, "{path}: {}", answer.text);
        answer.json()
    };

    let product = json!({"display_name": "ASA", "filament_type": "ASA", "color_rgba": "112233FF"});
    let made = change(Method::POST, PRODUCTS, product).await;
    let price = json!({"default_price_minor": 2499, "low_stock_threshold": 1});
    let priced = change(Method::PATCH, "/api/v1/products/6", price).await;
    let received = change(Method::POST, SPOOLS, json!({"product_id": 6})).await;
    let moved = json!({"location": "Loft", "notes": "from a friend"});
    let moved = change(Method::PATCH, "/api/v1/spools/8", moved).await;
    let empty = json!({"action": "empty"});
    let emptied = change(Method::POST, "/api/v1/spools/8/events", empty).await;

    assert_eq!(made["id"], 6);
    let product = stock.product(6).await;
    assert_eq!(product["product"], priced);
    assert_eq!(product["low_stock"], true);
    assert_eq!(product["counts"]["empty"], 1);
    // Python answers a change with the spool as this route shows it.
    let spool = stock.get_as(&editor, "/api/v1/spools/8").await.json();
    assert_eq!(spool["events"][0], emptied["event"]);
    assert_eq!(spool["events"][1], received["events"][0]);
    assert_eq!(spool["notes"], moved["notes"]);
    assert_eq!(spool["state"], "empty");
    let same = change(Method::PATCH, "/api/v1/spools/8", json!({"notes": "same"})).await;
    let spool = stock.get_as(&editor, "/api/v1/spools/8").await.json();
    assert_eq!(spool, same);
}
