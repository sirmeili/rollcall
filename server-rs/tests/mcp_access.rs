//! Who may use the MCP endpoint (ADR-0006, ADR-0027): only a machine token, only from
//! TRUSTED_NETWORKS, and with it only the tools that its role allows.

mod support;

use std::collections::BTreeMap;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use support::answer::send;
use support::callers::{WRITES, cookie};
use support::mcp::{Agent, MCP, message, post};
use support::program::ADMIN_TOKEN;
use support::server::Server;

fn list_tools(server: &Server) -> RequestBuilder {
    post(server, &message("tools/list", &json!({})))
}

fn names(tools: &[Value]) -> Vec<&str> {
    let names = tools.iter().map(|tool| tool["name"].as_str().unwrap());
    names.collect()
}

#[tokio::test]
async fn no_token_or_an_unknown_one_is_refused() {
    let server = Server::start();
    let refused = send(list_tools(&server)).await;
    assert_snapshot!(refused.summary());

    for authorization in [
        "Bearer rcm_not-a-token-we-made",
        "Bearer ftm_not-a-token-we-made",
        "Bearer ",
        "Basic dXNlcjpwYXNz",
    ] {
        let request = list_tools(&server).header("Authorization", authorization);
        let answer = send(request).await;
        assert_eq!(answer.summary(), refused.summary(), "{authorization}");
    }
}

#[tokio::test]
async fn a_signed_in_user_is_refused_as_one_without_a_token() {
    let server = Server::start();
    let session = server.session("admin").await;

    let request = list_tools(&server).header("Cookie", cookie(&session));
    let answer = send(request.header(WRITES.0, WRITES.1)).await;

    assert_eq!(answer.status, 401);
    assert_eq!(answer.header("www-authenticate"), Some("Bearer"));
}

#[tokio::test]
async fn a_scanner_and_the_admin_token_are_refused() {
    let server = Server::start();
    server.store_device_token("rcd_scanner").await;

    let scanner = send(list_tools(&server).bearer_auth("rcd_scanner")).await;
    let admin = send(list_tools(&server).bearer_auth(ADMIN_TOKEN)).await;

    assert_snapshot!(scanner.summary());
    assert_eq!(admin.summary(), scanner.summary());
}

/// Whatever the token: the answer doesn't tell whether it is a good one.
#[tokio::test]
async fn a_token_from_outside_the_local_network_is_refused() {
    let server = Server::start();
    let agent = Agent::new(&server, "editor").await;
    // A proxy on this machine is believed, so this is where the client is.
    let from_outside = |token: &str| {
        let request = list_tools(&server).header("X-Forwarded-For", "203.0.113.7");
        request.bearer_auth(token)
    };

    let refused = send(from_outside(&agent.token)).await;

    assert_snapshot!(refused.summary());
    for token in [ADMIN_TOKEN, "rcm_unknown"] {
        let answer = send(from_outside(token)).await;
        assert_eq!(answer.summary(), refused.summary(), "{token}");
    }
}

/// Each way to ask is refused without a token, before anything of the message is looked at.
#[tokio::test]
async fn nothing_is_answered_without_a_token() {
    let server = Server::start();
    for method in [Method::GET, Method::POST, Method::DELETE] {
        let answer = send(server.request(method.clone(), MCP).body("{not JSON")).await;
        assert_eq!(answer.status, 401, "{method}");
    }
}

#[tokio::test]
async fn a_revoked_token_is_refused_at_once() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;
    assert!(!agent.offered().await.is_empty());

    let revoked = "UPDATE machine_token SET revoked_at = '2026-11-02 08:00:00.000000'";
    server.sql(revoked).await;

    assert_eq!(agent.ask("tools/list", &json!({})).await.status, 401);
}

/// Tokens began with `ftm_` before the server was renamed.
#[tokio::test]
async fn an_old_token_and_any_case_of_bearer_are_accepted() {
    let server = Server::start();
    server.store_machine_token("ftm_old-token", "viewer").await;

    for authorization in ["Bearer ftm_old-token", "bEARER ftm_old-token"] {
        let request = list_tools(&server).header("Authorization", authorization);
        assert_eq!(send(request).await.status, 200, "{authorization}");
    }
}

#[tokio::test]
async fn a_request_updates_when_the_token_was_last_used() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;
    let used = "SELECT count(*) FROM machine_token WHERE last_used_at IS NOT NULL";
    assert_eq!(server.count(used).await, 0);

    agent.offered().await;

    assert_eq!(server.count(used).await, 1);
}

// --- Tools by role -----------------------------------------------------------------------------

/// Every tool with its description and schemas, as an Admin's agent is offered them. What the
/// schemas have in common comes once, after the tools.
#[tokio::test]
async fn every_tool_is_described() {
    let server = Server::start();
    let mut tools = Agent::new(&server, "admin").await.offered().await;
    let mut shared = BTreeMap::new();

    for tool in &mut tools {
        for schema in ["inputSchema", "outputSchema"] {
            let schema = tool[schema].as_object_mut().unwrap();
            let Some(Value::Object(definitions)) = schema.remove("$defs") else {
                continue;
            };
            let listed = definitions.into_iter().map(|(name, definition)| {
                let first = shared.entry(name.clone()).or_insert(definition.clone());
                // Two models have the same name, so the second one stays with its tool.
                let is_shared = *first == definition;
                (
                    name,
                    if is_shared {
                        json!("shared")
                    } else {
                        definition
                    },
                )
            });
            schema.insert("$defs".to_owned(), listed.collect());
        }
    }

    assert_json_snapshot!(
        json!({"tools": in_order(json!(tools)), "$defs": in_order(json!(shared))})
    );
}

/// With the names of each object in order, except a schema's properties: a reader sees theirs.
fn in_order(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(in_order).collect(),
        Value::Object(fields) => {
            let mut fields: Vec<(String, Value)> = fields
                .into_iter()
                .map(|(name, value)| match value {
                    Value::Object(properties) if name == "properties" => {
                        let properties = properties.into_iter();
                        let properties = properties.map(|(name, it)| (name, in_order(it)));
                        (name, Value::Object(properties.collect()))
                    }
                    value => (name, in_order(value)),
                })
                .collect();
            fields.sort_by(|(one, _), (other, _)| one.cmp(other));
            Value::Object(fields.into_iter().collect())
        }
        other => other,
    }
}

#[tokio::test]
async fn a_token_is_offered_only_the_tools_that_its_role_allows() {
    let server = Server::start();
    let viewer = Agent::new(&server, "viewer").await.offered().await;
    let editor = Agent::new(&server, "editor").await.offered().await;
    let admin = Agent::new(&server, "admin").await.offered().await;

    assert_eq!(
        names(&viewer),
        ["stock_lookup", "catalog_search", "shopping_list"]
    );
    for tool in &viewer {
        assert!(admin.contains(tool));
    }
    assert_eq!(editor, admin);
}

/// Before its arguments are looked at, so a Viewer's agent learns nothing else.
#[tokio::test]
async fn a_tool_above_the_tokens_role_is_refused_as_rest_refuses_it() {
    let server = Server::start();
    let viewer = Agent::new(&server, "viewer").await;
    let for_viewers = viewer.offered().await;
    let admin = Agent::new(&server, "admin").await.offered().await;

    for tool in names(&admin) {
        if names(&for_viewers).contains(&tool) {
            continue;
        }
        let refused = viewer.refused(tool, json!({})).await;
        assert_eq!(refused, "requires the editor role", "{tool}");
    }
}

#[tokio::test]
async fn an_unknown_tool_is_a_tool_error() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;

    let refused = agent.refused("drop_tables", json!({})).await;

    assert_eq!(refused, "no tool named drop_tables");
}
