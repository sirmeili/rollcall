//! The MCP tools for stock, the catalog, the shopping list and the printers. Each gives the same
//! as the REST read it wraps, and its refusals are tool errors (ADR-0027). The tools for print
//! requests are in `tests/mcp_requests.rs`.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use serde_json::{Value, json};
use support::answer::send;
use support::fake_broker::FakeBroker;
use support::mcp::{Agent, in_order};
use support::printers::{PAUSED_NAME, Watched, capture, first};
use support::requests::{APPROVED, Desk, SUBMITTED};
use support::server::Server;

const INVENTORY: &str = "/api/v1/inventory";
const CATALOG: &str = "/api/v1/catalog";
const LIST: &str = "/api/v1/shopping-list";

/// What REST gives the same token.
async fn rest(server: &Server, agent: &Agent<'_>, path: &str) -> Value {
    let answer = send(server.get(path).bearer_auth(&agent.token)).await;
    assert_eq!(answer.status, 200, "{}", answer.text);
    answer.json()
}

/// What a tool says to each of these arguments, which it never repeats.
async fn told(agent: &Agent<'_>, tool: &str, cases: &[Value]) -> String {
    let mut said = String::new();
    for arguments in cases {
        let answer = agent.refused(tool, arguments.clone()).await;
        assert!(!answer.contains("rcm_secret"), "{answer}");
        let asked = arguments.to_string();
        let asked = if asked.len() > 300 { "(long)" } else { &asked };
        said += &format!("{asked}\n{answer}\n\n");
    }
    said
}

// --- Stock -------------------------------------------------------------------------------------

#[tokio::test]
async fn stock_lookup_gives_the_products_that_match_every_word() {
    let desk = Desk::new().await;
    let server = &desk.shelf.server;
    let agent = Agent::new(server, "viewer").await;
    let inventory = rest(server, &agent, INVENTORY).await;

    for (query, expected) in [
        ("black", vec!["Almost black", "Black PLA Basic"]),
        ("BLACK  pla\tbasic", vec!["Black PLA Basic"]),
        // The material, and the color without its alpha.
        ("petg", vec!["Almost black", "Cream PETG"]),
        ("C12E1F", vec!["Shop red"]),
        ("c12e1fff", vec![]),
        ("black red", vec![]),
        // No words at all, which every product matches.
        (
            " ",
            vec!["Almost black", "Black PLA Basic", "Cream PETG", "Shop red"],
        ),
    ] {
        let found = agent.call("stock_lookup", json!({"query": query})).await;

        let name = |card: &Value| card["product"]["display_name"].as_str().unwrap().to_owned();
        let found = found.as_array().unwrap();
        let names: Vec<String> = found.iter().map(name).collect();
        assert_eq!(names, expected, "{query}");
        let cards = inventory.as_array().unwrap().iter();
        let cards: Vec<&Value> = cards.filter(|card| names.contains(&name(card))).collect();
        assert_eq!(found.iter().collect::<Vec<_>>(), cards, "{query}");
    }
}

/// The text in the answer is written as Python writes JSON.
#[tokio::test]
async fn what_a_tool_gives_is_sent_twice() {
    let desk = Desk::new().await;
    desk.sql("UPDATE product SET display_name = 'Crème \"PETG\" 😀' WHERE id = 3")
        .await;
    let agent = Agent::new(&desk.shelf.server, "viewer").await;

    let call = json!({"name": "stock_lookup", "arguments": {"query": "crème"}});
    let answer = agent.ask("tools/call", &call).await;

    assert_json_snapshot!(in_order(answer.json()));
}

#[tokio::test]
async fn a_bad_query_is_a_tool_error_that_never_repeats_it() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;
    let cases = [
        json!({}),
        json!({"query": ""}),
        json!({"query": "rcm_secret".repeat(20)}),
        json!({"query": 5}),
        json!({"query": null}),
    ];

    let stock = told(&agent, "stock_lookup", &cases).await;

    assert_snapshot!(stock);
    assert_eq!(told(&agent, "catalog_search", &cases).await, stock);
}

// --- Catalog -----------------------------------------------------------------------------------

#[tokio::test]
async fn catalog_search_gives_the_colors_that_match_every_word() {
    let desk = Desk::new().await;
    let server = &desk.shelf.server;
    let agent = Agent::new(server, "viewer").await;
    let catalog = rest(server, &agent, CATALOG).await;

    for (query, expected) in [
        ("white", vec!["Jade White"]),
        ("JADE white pla", vec!["Jade White"]),
        (
            "basic",
            vec!["Black", "Jade White", "Arctic Whisper", "Red"],
        ),
        ("petg", vec!["Cream"]),
        ("10101", vec!["Black"]),
        ("9cdbd9", vec!["Arctic Whisper"]),
        ("9cdbd9 ffffff", vec!["Arctic Whisper"]),
        ("white petg", vec![]),
    ] {
        let found = agent.call("catalog_search", json!({"query": query})).await;

        let mut kept = catalog.clone();
        let lines = kept["lines"].as_array_mut().unwrap();
        for line in lines.iter_mut() {
            let colors = line["colors"].as_array_mut().unwrap();
            colors.retain(|color| expected.contains(&color["name"].as_str().unwrap()));
        }
        lines.retain(|line| line["colors"] != json!([]));
        assert_eq!(found, kept, "{query}");
        let colors = found["lines"].as_array().unwrap().iter();
        let colors = colors.flat_map(|line| line["colors"].as_array().unwrap());
        let names: Vec<&str> = colors.map(|it| it["name"].as_str().unwrap()).collect();
        assert_eq!(names, expected, "{query}");
    }
}

// --- Shopping list -----------------------------------------------------------------------------

/// What a request is short of, and what is wanted by hand, some of it on order.
async fn with_shopping(desk: &Desk) {
    let id = desk.submitted(json!({})).await;
    desk.approved(id, &[1500]).await;
    let body = json!({"product_id": 2, "spools": 2});
    desk.shelf.post(&format!("{LIST}/hand-reasons"), body).await;
    let path = format!("{LIST}/items/2/on-order");
    desk.shelf.put(&path, json!({"on_order": 1})).await;
}

/// A Viewer doesn't see whose request it is, nor its title.
#[tokio::test]
async fn shopping_list_gives_what_the_tokens_role_sees() {
    let desk = Desk::new().await;
    with_shopping(&desk).await;
    let server = &desk.shelf.server;

    let mut lists = Vec::new();
    for role in ["viewer", "editor", "admin"] {
        let agent = Agent::new(server, role).await;
        let found = agent.call("shopping_list", json!({})).await;
        assert_eq!(found, rest(server, &agent, LIST).await, "{role}");
        lists.push(found);
    }

    assert!(!lists[0].to_string().contains("Lamp"));
    assert!(lists[1].to_string().contains("Lamp"));
    assert_eq!(lists[1], lists[2]);
}

#[tokio::test]
async fn shopping_list_add_adds_by_hand_under_the_tokens_name() {
    let desk = Desk::new().await;
    let server = &desk.shelf.server;
    let agent = Agent::new(server, "editor").await;

    // The second has no product yet, so it gets one.
    for (arguments, name) in [
        (json!({"product_id": 2, "spools": 2}), "Shop red"),
        (
            json!({"catalog_color": "jade", "spools": "1"}),
            "Jade White PLA Basic",
        ),
    ] {
        let found = agent.call("shopping_list_add", arguments).await;

        assert_eq!(found, rest(server, &agent, LIST).await);
        let lines = found["lines"].as_array().unwrap().iter();
        let items = lines.flat_map(|line| line["items"].as_array().unwrap());
        let mut items = items.chain(found["not_in_catalog"].as_array().unwrap());
        let item = items.find(|item| item["product"]["display_name"] == name);
        let item = item.unwrap();
        assert_eq!(item["reasons"][0]["kind"], "hand");
        assert_eq!(item["reasons"][0]["by"], "rcm_editor-token");
        assert_eq!(item["shopping_history"][0]["by"], "rcm_editor-token");
    }

    let stored = desk
        .shelf
        .stored(&["shopping_hand_reason", "product"])
        .await;
    assert_snapshot!(stored);
}

/// The message that REST has for each, but for where the problem is: there are no `body` and
/// `query` here.
#[tokio::test]
async fn what_shopping_list_add_refuses_is_a_tool_error() {
    let desk = Desk::new().await;
    let agent = Agent::new(&desk.shelf.server, "editor").await;

    let said = told(
        &agent,
        "shopping_list_add",
        &[
            json!({}),
            json!({"spools": 1}),
            json!({"product_id": 1, "catalog_color": "jade", "spools": 1}),
            json!({"product_id": 1, "spools": 0}),
            json!({"product_id": 1, "spools": 1000}),
            json!({"product_id": "Black PLA Basic", "spools": 1.5}),
            json!({"product_id": 1, "spools": 1, "color": "rcm_secret"}),
            json!({"catalog_color": "no-such-color", "spools": 1}),
            json!({"catalog_color": "", "spools": 1}),
            json!({"product_id": 999, "spools": 1}),
        ],
    )
    .await;

    assert_snapshot!(said);
    assert_eq!(
        desk.shelf.stored(&["shopping_hand_reason"]).await,
        "shopping_hand_reason\n\n"
    );
}

#[tokio::test]
async fn an_empty_shopping_list_is_given_too() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;

    assert_json_snapshot!(agent.call("shopping_list", json!({})).await);
}

// --- Printers ----------------------------------------------------------------------------------

#[tokio::test]
async fn printer_status_gives_each_printer_with_its_slots() {
    let desk = Desk::new().await;
    // A spool in slot 1, and slot 2 empty. The other printer was never heard.
    desk.sql(
        "UPDATE printer SET last_report_at = strftime('%Y-%m-%d %H:%M:%f000', 'now', '-1 minute')
         WHERE id = 1;
         INSERT INTO printer_slot
             (printer_id, ams_index, tray_index, spool_id, filament_type, color_rgba, remaining_pct,
              updated_at)
         VALUES (1, 0, 0, 1, 'PLA', '000000FF', 78, '2026-11-03 08:00:00.000000'),
                (1, 0, 1, NULL, NULL, NULL, NULL, '2026-11-03 08:00:00.000000')",
    )
    .await;
    let agent = Agent::new(&desk.shelf.server, "editor").await;

    let mut found = agent.call("printer_status", json!({})).await;

    for printer in found.as_array_mut().unwrap() {
        if !printer["last_report_at"].is_null() {
            printer["last_report_at"] = json!("<a minute ago>");
        }
    }
    assert_json_snapshot!(found);
}

/// What a printer does now, as printer status on the web app's pages has it.
#[tokio::test]
async fn printer_status_shows_a_job_while_it_prints() {
    let server = Server::start();
    let broker = FakeBroker::start();
    let admin = server.machine_token("admin").await;
    let printer = Watched::add(&server, &admin, &broker, "P1S", "01P00A1").await;
    let agent = Agent::new(&server, "editor").await;

    let reports = capture("p1s-print-paused");
    printer.play(&reports[..first(&reports, 0, "PAUSE")]);
    printer.settled().await;
    let found = agent.call("printer_status", json!({})).await;

    assert_eq!(found[0]["online"], true, "{found}");
    assert_eq!(found[0]["connection"], "connected");
    assert_eq!(found[0]["current_job"]["name"], PAUSED_NAME);
    assert_eq!(found[0], printer.status().await);
}

// --- Arguments ---------------------------------------------------------------------------------

/// An agent may send more than a tool asks for.
#[tokio::test]
async fn an_argument_that_a_tool_does_not_know_is_left_out() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let agent = Agent::new(&desk.shelf.server, "admin").await;
    let grams = desk.grams(id, &[100]).await;

    for (tool, arguments) in [
        ("stock_lookup", json!({"query": "black", "more": 1})),
        ("shopping_list", json!({"more": 1})),
        ("printer_status", json!({"more": 1})),
        ("request_list", json!({"more": 1})),
        ("request_get", json!({"request_id": id, "more": 1})),
        (
            "request_set_status",
            json!({
                "request_id": id, "from_status": SUBMITTED, "to_status": APPROVED,
                "grams": grams, "photos": ["x"],
            }),
        ),
    ] {
        agent.call(tool, arguments).await;
    }
}
