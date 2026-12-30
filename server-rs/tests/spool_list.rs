//! `GET /api/v1/spools`: what the list shows, which spools it picks, and what it refuses.
//! Who may read it is in reading.rs.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use nix::sys::signal::{Signal, kill};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::server::Server;

const SPOOLS: &str = "/api/v1/spools";

/// A server with the products and spools in seeds/stock.sql, and a token to read them with.
struct Stock {
    server: Server,
    viewer: String,
}

impl Stock {
    async fn new() -> Self {
        let server = Server::start();
        server.sql(include_str!("seeds/stock.sql")).await;
        let viewer = server.machine_token("viewer").await;
        Self { server, viewer }
    }

    async fn list(&self, query: &str) -> Answer {
        let path = format!("{SPOOLS}{query}");
        send(self.server.get(&path).bearer_auth(&self.viewer)).await
    }

    /// The IDs of the spools a query finds, in order.
    async fn found(&self, query: &str) -> Vec<i64> {
        let answer = self.list(query).await;
        assert_eq!(answer.status, 200, "{query}: {}", answer.text);
        let page = answer.json();
        let items = page["items"].as_array().unwrap();
        items.iter().map(|s| s["id"].as_i64().unwrap()).collect()
    }
}

#[tokio::test]
async fn it_shows_each_spool_with_its_product_price_and_slot() {
    let stock = Stock::new().await;

    let answer = stock.list("").await;

    assert_eq!(answer.status, 200);
    assert_json_snapshot!(answer.json());
}

/// The snapshot above has the fields and their order. This has the bytes: no spaces, and text
/// as it is rather than as `\u` escapes, except for control characters.
#[tokio::test]
async fn it_is_written_as_compact_json() {
    let stock = Stock::new().await;
    stock
        .server
        .sql("UPDATE spool SET location = notes WHERE id = 6")
        .await;

    let one = stock.list("?product_id=5").await;

    assert_snapshot!(one.summary());
}

#[tokio::test]
async fn it_is_empty_without_spools() {
    let server = Server::start();
    let viewer = server.machine_token("viewer").await;

    let answer = send(server.get(SPOOLS).bearer_auth(viewer)).await;

    let empty = r#"{"items":[],"total":0,"limit":50,"offset":0}"#;
    assert_eq!((answer.status, answer.text.as_str()), (200, empty));
}

#[tokio::test]
async fn it_finds_spools_by_each_filter() {
    let stock = Stock::new().await;

    for (query, expected) in [
        // By state, which may be repeated. A spool with every event undone is unknown.
        ("?state=open", vec![5, 2]),
        ("?state=open&state=empty", vec![5, 3, 2]),
        ("?state=unknown", vec![4]),
        ("?state=unknown&state=sealed&state=sealed", vec![7, 6, 4, 1]),
        // By product.
        ("?product_id=1", vec![7, 2, 1]),
        ("?product_id=999", vec![]),
        ("?product_id=-1", vec![]),
        // By filament type, whatever the case and the spaces around it.
        ("?type=%20petg", vec![4]),
        ("?type=PLA&state=open", vec![5, 2]),
        ("?type=PL", vec![]),
        ("?type=", vec![]),
        // By the whole of the location.
        ("?location=SHELF+A%20", vec![7, 5, 1]),
        ("?location=shelf", vec![]),
        // By any part of the name, the type, the location or the notes.
        ("?q=petg", vec![4]),
        ("?q=shelf", vec![7, 5, 1]),
        ("?q=jade", vec![5]),
        ("?q=100%25", vec![2]),
        ("?q=_", vec![3]),
        ("?q=k%5Cs", vec![4]),
        ("?q=%F0%9F%98%80", vec![6]),
        ("?q=%20%20", vec![7, 6, 5, 4, 3, 2, 1]),
        ("?q=", vec![7, 6, 5, 4, 3, 2, 1]),
        // Only plain letters are found in either case. The rest are found as they are stored.
        ("?q=for%C3%AAt", vec![4]),
        ("?q=%C3%BCber", vec![]),
        // Several filters at once.
        (
            "?q=shelf&product_id=1&state=sealed&type=pla&limit=1",
            vec![7],
        ),
        // Given twice, the last one counts.
        ("?product_id=2&product_id=5", vec![6]),
        // Anything else is ignored.
        ("?sort=price&States=open&product_id=2", vec![3]),
    ] {
        assert_eq!(stock.found(query).await, expected, "{query}");
    }
}

#[tokio::test]
async fn it_is_given_a_page_at_a_time() {
    let stock = Stock::new().await;

    for (query, ids, page) in [
        ("?limit=2", vec![7, 6], json!([7, 2, 0])),
        ("?limit=2&offset=2", vec![5, 4], json!([7, 2, 2])),
        ("?limit=200&offset=6", vec![1], json!([7, 200, 6])),
        ("?offset=7", vec![], json!([7, 50, 7])),
        ("?state=open&limit=1&offset=1", vec![2], json!([2, 1, 1])),
        // Whole numbers in the other ways Python's server reads them.
        ("?limit=%202%20&offset=%2B1", vec![6, 5], json!([7, 2, 1])),
        ("?limit=2.0&offset=0_1", vec![6, 5], json!([7, 2, 1])),
    ] {
        let answer = stock.list(query).await.json();
        assert_eq!(stock.found(query).await, ids, "{query}");
        let shown: Value = json!([answer["total"], answer["limit"], answer["offset"]]);
        assert_eq!(shown, page, "{query}");
    }
}

#[tokio::test]
async fn it_says_what_is_wrong_with_each_value_without_repeating_it() {
    let stock = Stock::new().await;
    let long = "x".repeat(101);
    let mut answers = Vec::new();

    for query in [
        "?state=lost".to_owned(),
        "?state=open&state=&state=OPEN".to_owned(),
        "?limit=0".to_owned(),
        "?limit=201".to_owned(),
        "?offset=-1".to_owned(),
        "?product_id=".to_owned(),
        "?product_id=1.5".to_owned(),
        "?limit=ten&limit=10&offset=0x1".to_owned(),
        "?limit=10&limit=ten".to_owned(),
        format!("?q={long}&location={long}&type={long}&product_id=a&state=b&limit=c&offset=d"),
    ] {
        let answer = stock.list(&query).await;
        assert_eq!(answer.status, 422, "{query}");
        answers.push(json!({ "query": query, "answer": answer.json() }));
    }
    // The bytes too, for the order of the fields.
    let one = r#"{"detail":[{"type":"int_parsing","loc":["query","product_id"],"msg":"Input should be a valid integer, unable to parse string as an integer"}]}"#;
    assert_eq!(stock.list("?product_id=5.").await.text, one);
    // As long as is allowed, counted in characters.
    let longest = "%C3%A9".repeat(100);
    assert!(stock.found(&format!("?q={longest}")).await.is_empty());

    assert_json_snapshot!(answers);
}

#[tokio::test]
async fn it_can_only_be_read_with_get() {
    let stock = Stock::new().await;

    for method in [Method::HEAD, Method::PUT, Method::DELETE, Method::OPTIONS] {
        let request = stock.server.request(method.clone(), SPOOLS);
        let answer = send(request.bearer_auth(&stock.viewer)).await;

        assert_eq!(answer.status, 405, "{method}");
        assert_eq!(answer.header("allow"), Some("GET"), "{method}");
        assert_eq!(answer.header("content-length"), Some("31"), "{method}");
        let body = if method == Method::HEAD {
            ""
        } else {
            r#"{"detail":"Method Not Allowed"}"#
        };
        assert_eq!(answer.text, body, "{method}");
    }
}

/// Adding, changing and opening a spool are other routes under the same path.
#[tokio::test]
async fn the_routes_beside_it_still_answer() {
    let stock = Stock::new().await;
    let editor = stock.server.machine_token("editor").await;
    let spool = json!({ "product_id": 5, "location": "Drawer" });

    let request = stock.server.request(Method::POST, SPOOLS).json(&spool);
    let added = send(request.bearer_auth(&editor)).await;
    let moved = json!({ "spool_ids": [8], "location": "Loft" });
    let request = stock.server.request(Method::PATCH, SPOOLS).json(&moved);
    let changed = send(request.bearer_auth(&editor)).await;
    let detail = send(stock.server.get("/api/v1/spools/8").bearer_auth(&editor)).await;
    let slash = send(stock.server.get("/api/v1/spools/").bearer_auth(&editor)).await;

    assert_eq!(added.status, 201, "{}", added.text);
    assert_eq!(changed.status, 200, "{}", changed.text);
    // The list shows at once what they changed.
    let listed = stock.list("?limit=1").await.json();
    assert_eq!(listed["total"], 8);
    assert_eq!(listed["items"], changed.json());
    assert_eq!(listed["items"][0]["location"], "Loft");
    assert_eq!(detail.json()["location"], "Loft");
    assert_eq!(slash.status, 404);
}

#[tokio::test]
async fn a_large_body_is_refused() {
    let stock = Stock::new().await;

    let request = stock.server.get(SPOOLS).body("x".repeat(16 * 1024 + 1));
    let too_large = send(request.bearer_auth(&stock.viewer)).await;
    let request = stock.server.get(SPOOLS).body("x".repeat(16 * 1024));
    let ignored = send(request.bearer_auth(&stock.viewer)).await;

    assert_snapshot!(too_large.summary());
    assert_eq!(ignored.status, 200);
}

#[tokio::test]
async fn it_is_still_read_while_the_python_server_restarts() {
    let stock = Stock::new().await;

    kill(stock.server.program.python(), Signal::SIGKILL).unwrap();
    stock
        .server
        .program
        .wait_for_log("was killed by SIGKILL", 1);

    assert_eq!(stock.found("?limit=1").await, [7]);
}
