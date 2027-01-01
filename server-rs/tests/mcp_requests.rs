//! The MCP tools for print requests: the reads, the moves and the holds, with REST's rules and
//! refusals, each change recorded under the token's name (ADR-0027, ADR-0028).

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::mcp::Agent;
use support::requests::{APPROVED, CANCELLED, Desk, PRINTING, QUEUED, REJECTED, SUBMITTED, with};
use support::server::Server;
use support::shelf::{done, id_of};

/// The detail of REST's refusal as a tool error has it: as it is, or as JSON if it isn't text.
fn same(detail: &Value, refused: &str) -> bool {
    match detail {
        Value::String(text) => text == refused,
        other => serde_json::from_str::<Value>(refused).unwrap() == *other,
    }
}

/// The request as REST gives it to the same token.
async fn rest(desk: &Desk, agent: &Agent<'_>, id: i64) -> Value {
    let path = format!("/{id}");
    let answer = desk.ask_with_token(&agent.token, Method::GET, &path, &json!(null));
    done(answer.await)
}

/// A request for black, approved with these grams. Returns it as it is then.
async fn approved(desk: &Desk, grams: i64) -> Value {
    let id = desk.submitted(json!({})).await;
    desk.approved(id, &[grams]).await
}

// --- Reading -----------------------------------------------------------------------------------

#[tokio::test]
async fn request_list_gives_the_list_with_its_filters_and_order() {
    let desk = Desk::new().await;
    approved(&desk, 100).await;
    desk.submitted(json!({"title": "Plain"})).await;
    desk.submitted(json!({"title": "Urgent", "priority": "urgent"}))
        .await;
    let gone = desk.submitted(json!({"title": "Gone"})).await;
    desk.put_in(gone, CANCELLED).await;
    let agent = Agent::new(&desk.shelf.server, "editor").await;

    for (filters, query, titles) in [
        (json!({}), "", vec!["Urgent", "Lamp", "Plain"]),
        (
            json!({"tab": "active"}),
            "?tab=active",
            vec!["Urgent", "Lamp", "Plain"],
        ),
        (json!({"tab": "closed"}), "?tab=closed", vec!["Gone"]),
        (
            json!({"status": [SUBMITTED]}),
            "?status=submitted",
            vec!["Urgent", "Plain"],
        ),
        (
            json!({"status": [SUBMITTED, QUEUED], "mine": false}),
            "?status=submitted&status=queued",
            vec!["Urgent", "Lamp", "Plain"],
        ),
        (json!({"status": []}), "", vec!["Urgent", "Lamp", "Plain"]),
        // A token asked for nothing itself.
        (json!({"mine": true}), "?mine=true", vec![]),
    ] {
        let found = agent.call("request_list", filters.clone()).await;

        let rest = desk.ask_with_token(&agent.token, Method::GET, query, &json!(null));
        assert_eq!(found, done(rest.await), "{filters}");
        let rows = found.as_array().unwrap().iter();
        let found: Vec<&str> = rows.map(|row| row["title"].as_str().unwrap()).collect();
        assert_eq!(found, titles, "{filters}");
    }
}

#[tokio::test]
async fn request_get_gives_the_request_with_its_holds() {
    let desk = Desk::new().await;
    let id = id_of(&approved(&desk, 100).await);

    for role in ["editor", "admin"] {
        let agent = Agent::new(&desk.shelf.server, role).await;
        let found = agent.call("request_get", json!({"request_id": id})).await;

        assert_eq!(found, rest(&desk, &agent, id).await, "{role}");
        assert_eq!(found["choices"][0]["holds"][0]["grams"], 100);
    }
}

/// The grams that each filament wants, holds and is short of, and what else there is of it.
#[tokio::test]
async fn check_request_says_what_a_request_is_short_of() {
    let desk = Desk::new().await;
    let agent = Agent::new(&desk.shelf.server, "editor").await;
    let check = async |id: i64| agent.call("check_request", json!({"request_id": id})).await;
    let mut checked = Vec::new();

    // Nobody has said how much it takes.
    let id = desk.submitted(json!({"title": "Not weighed"})).await;
    checked.push(check(id).await);

    // The open spool has 300 g of the 1300 g on the shelf.
    let id = desk.submitted(json!({"title": "Covered"})).await;
    let covered = desk.approved(id, &[200]).await;
    checked.push(check(id).await);

    // A hold that was made smaller leaves the rest for others.
    let hold = &covered["choices"][0]["holds"][0];
    let less = json!({"from_status": QUEUED, "spool_id": hold["spool_id"], "grams": 50});
    let path = format!("/{id}/holds/{}", hold["id"]);
    done(desk.ask(&desk.admin, Method::PUT, &path, &less).await);
    checked.push(check(id).await);

    // More than there is, of a catalog color, and a filament that nobody has.
    let choices = json!([{"catalog_color": "black"}, {"catalog_color": "jade"}]);
    let id = desk
        .submitted(json!({"title": "Short", "choices": choices}))
        .await;
    desk.approved(id, &[2000, 10]).await;
    checked.push(check(id).await);

    assert_json_snapshot!(checked);
}

// --- Moving and holding ------------------------------------------------------------------------

/// Each of them answers with the request as it is then, and says in its history who did it.
#[tokio::test]
async fn a_change_is_made_under_the_tokens_name() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let agent = Agent::new(&desk.shelf.server, "admin").await;
    let changed = async |tool: &str, arguments: Value| {
        let arguments = with(json!({"request_id": id}), arguments);
        let found = agent.call(tool, arguments).await;
        assert_eq!(found, rest(&desk, &agent, id).await, "{tool}");
        found
    };

    let grams = desk.grams(id, &[100]).await;
    let found = changed(
        "request_set_status",
        json!({"from_status": SUBMITTED, "to_status": APPROVED, "grams": grams}),
    )
    .await;
    assert_eq!(found["status"], QUEUED);
    let choice = &found["choices"][0];
    let spool = &choice["holds"][0]["spool_id"];

    let added = json!({
        "choice_id": choice["id"], "from_status": QUEUED, "spool_id": spool, "grams": 50,
    });
    let found = changed("hold_add", added).await;
    // On the same spool, so they are one hold.
    let hold = &found["choices"][0]["holds"][0];
    assert_eq!(hold["grams"], 150);

    let set = json!({
        "hold_id": hold["id"], "from_status": QUEUED, "spool_id": spool, "grams": 60,
    });
    let found = changed("hold_set", set).await;
    // It is another hold now.
    let hold = &found["choices"][0]["holds"][0];
    assert_eq!(hold["grams"], 60);

    let released = json!({"hold_id": hold["id"], "from_status": QUEUED});
    let found = changed("hold_release", released).await;
    assert_eq!(found["choices"][0]["holds"], json!([]));

    let note = json!({"from_status": found["status"], "to_status": CANCELLED, "note": "No time."});
    let found = changed("request_set_status", note).await;
    let history = found["history"].as_array().unwrap().iter().rev();
    let history = history.map(|entry| {
        let part = |name: &str| entry[name].as_str().unwrap_or("-").to_owned();
        let parts = ["kind", "username", "token_name", "to_value", "note"];
        parts.map(part).join(" | ")
    });
    assert_snapshot!(history.collect::<Vec<_>>().join("\n"));
}

// --- Refusals ----------------------------------------------------------------------------------

/// Whatever REST refuses is a tool error with the same message, and changes nothing.
#[tokio::test]
async fn a_refusal_is_a_tool_error_with_rests_message() {
    let desk = Desk::new().await;
    let request = approved(&desk, 100).await;
    let id = id_of(&request);
    let choice = &request["choices"][0];
    let hold = &choice["holds"][0];
    let fresh = desk.submitted(json!({})).await;
    let held = desk.submitted(json!({})).await;
    desk.approved(held, &[100]).await;
    desk.put_in(held, APPROVED).await;
    let held_hold = desk.seen(&desk.admin, held).await["choices"][0]["holds"][0]["id"].clone();
    let moves = |id: i64| (Method::POST, format!("/{id}/moves"));
    let nothing = || json!(null);
    let editor = Agent::new(&desk.shelf.server, "editor").await;
    let admin = Agent::new(&desk.shelf.server, "admin").await;
    let before = desk.stored().await;

    let cases = [
        (
            "no such request",
            &editor,
            "request_get",
            json!({"request_id": 999}),
            (Method::GET, "/999".to_owned()),
            nothing(),
        ),
        (
            "no such request",
            &editor,
            "check_request",
            json!({"request_id": 999}),
            (Method::GET, "/999".to_owned()),
            nothing(),
        ),
        (
            "a closed status can't be filtered on",
            &editor,
            "request_list",
            json!({"status": [CANCELLED]}),
            (Method::GET, "?status=cancelled".to_owned()),
            nothing(),
        ),
        (
            "a move that only Admins make",
            &editor,
            "request_set_status",
            json!({"request_id": fresh}),
            moves(fresh),
            json!({"from_status": SUBMITTED, "to_status": REJECTED, "note": "Too big."}),
        ),
        (
            "a move without its reason",
            &admin,
            "request_set_status",
            json!({"request_id": fresh}),
            moves(fresh),
            json!({"from_status": SUBMITTED, "to_status": REJECTED, "note": "  "}),
        ),
        (
            "a move from a status that it has left",
            &admin,
            "request_set_status",
            json!({"request_id": fresh}),
            moves(fresh),
            json!({"from_status": APPROVED, "to_status": QUEUED}),
        ),
        (
            "a move that there isn't",
            &admin,
            "request_set_status",
            json!({"request_id": fresh}),
            moves(fresh),
            json!({"from_status": SUBMITTED, "to_status": PRINTING}),
        ),
        (
            "an approval without grams",
            &admin,
            "request_set_status",
            json!({"request_id": fresh}),
            moves(fresh),
            json!({"from_status": SUBMITTED, "to_status": APPROVED}),
        ),
        (
            "more than the spool has",
            &editor,
            "hold_add",
            json!({"request_id": id, "choice_id": choice["id"]}),
            (
                Method::POST,
                format!("/{id}/choices/{}/holds", choice["id"]),
            ),
            json!({"from_status": QUEUED, "spool_id": hold["spool_id"], "grams": 5000}),
        ),
        (
            "no such choice",
            &editor,
            "hold_add",
            json!({"request_id": id, "choice_id": 999}),
            (Method::POST, format!("/{id}/choices/999/holds")),
            json!({"from_status": QUEUED, "spool_id": 1, "grams": 1}),
        ),
        (
            "no such hold",
            &editor,
            "hold_set",
            json!({"request_id": id, "hold_id": 999}),
            (Method::PUT, format!("/{id}/holds/999")),
            json!({"from_status": QUEUED, "spool_id": 1, "grams": 1}),
        ),
        (
            "a hold of an approved request, which only Admins change",
            &editor,
            "hold_release",
            json!({"request_id": held, "hold_id": held_hold, "from_status": APPROVED}),
            (
                Method::DELETE,
                format!("/{held}/holds/{held_hold}?from_status=approved"),
            ),
            nothing(),
        ),
    ];

    let mut said = String::new();
    for (what, agent, tool, arguments, (method, path), body) in cases {
        let arguments = if body.is_null() {
            arguments
        } else {
            with(arguments, body.clone())
        };
        let refused = agent.refused(tool, arguments).await;

        let rest = desk
            .ask_with_token(&agent.token, method, &path, &body)
            .await;
        assert!(rest.status >= 400, "{what}: {}", rest.text);
        assert!(same(&rest.json()["detail"], &refused), "{what}: {refused}");
        said += &format!("{what} ({})\n{refused}\n\n", rest.status);
    }

    assert_snapshot!(said);
    assert_eq!(desk.stored().await, before);
}

/// What isn't a value that the tool takes, in its own words and never repeated.
#[tokio::test]
async fn bad_arguments_are_a_tool_error() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let agent = Agent::new(&desk.shelf.server, "admin").await;
    let moved = |more: Value| {
        let good = json!({"request_id": id, "from_status": SUBMITTED, "to_status": REJECTED});
        ("request_set_status", with(good, more))
    };
    let hold = json!({
        "request_id": "one", "choice_id": 1.5, "hold_id": null, "from_status": "rcm_secret",
        "spool_id": [], "grams": 0,
    });
    let cases = [
        ("request_list", json!({"tab": "all"})),
        (
            "request_list",
            json!({"tab": null, "status": "submitted", "mine": "maybe"}),
        ),
        (
            "request_list",
            json!({"status": [SUBMITTED, "rcm_secret", 5]}),
        ),
        ("request_get", json!({})),
        ("request_get", json!({"request_id": "rcm_secret"})),
        ("check_request", json!({"request_id": null})),
        ("request_set_status", json!({})),
        moved(json!({"from_status": "rcm_secret", "to_status": 5})),
        moved(json!({"note": null})),
        moved(json!({"note": "a".repeat(5000)})),
        moved(json!({"grams": []})),
        moved(json!({"grams": {"x": 1, "1": "rcm_secret", "2": 0, "3": -5}})),
        moved(json!({"grams": {"1": 100_000_000}})),
        ("hold_add", json!({})),
        ("hold_add", hold.clone()),
        ("hold_set", json!({})),
        ("hold_set", hold.clone()),
        ("hold_release", json!({})),
        ("hold_release", hold),
    ];

    let mut said = String::new();
    for (tool, arguments) in cases {
        let refused = agent.refused(tool, arguments.clone()).await;
        let arguments = arguments.to_string();
        let asked = if arguments.len() > 400 {
            "(long)"
        } else {
            &arguments
        };
        assert!(!refused.contains("rcm_secret"), "{refused}");
        said += &format!("{tool} {asked}\n{refused}\n\n");
    }

    assert_snapshot!(said);
}

/// The Python server told an agent nothing about this one but that its request was wrong.
#[tokio::test]
async fn more_grams_than_a_request_has_filaments_is_a_tool_error() {
    let server = Server::start();
    let agent = Agent::new(&server, "editor").await;
    let grams: Value = (1..=21).map(|id| (id.to_string(), json!(5))).collect();

    let arguments = json!({
        "request_id": 1, "from_status": "submitted", "to_status": "approved", "grams": grams,
    });
    let told = agent.refused("request_set_status", arguments).await;

    let why = "Dictionary should have at most 20 items after validation, not more";
    let expected = json!([{"type": "too_long", "loc": ["grams"], "msg": why}]);
    assert_eq!(serde_json::from_str::<Value>(&told).unwrap(), expected);
}

/// A number may come as text, as in REST.
#[tokio::test]
async fn a_number_may_be_text() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    let agent = Agent::new(&desk.shelf.server, "editor").await;

    for request in [json!(id.to_string()), json!(1.0), json!(" 1 "), json!(true)] {
        let found = agent
            .call("request_get", json!({"request_id": request}))
            .await;
        assert_eq!(found["id"], id, "{request}");
    }
}
