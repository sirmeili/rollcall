//! How the MCP endpoint speaks Streamable HTTP: each POST is a request of its own, answered with
//! JSON, and there are no sessions (ADR-0027).

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::{Method, RequestBuilder};
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::send;
use support::mcp::{Agent, MCP, in_order, message, post};
use support::server::Server;

/// The first message of a client that speaks this version of the protocol.
fn hello(version: &str) -> Value {
    json!({
        "protocolVersion": version, "capabilities": {},
        "clientInfo": {"name": "test", "version": "1"},
    })
}

/// What a client that connects is told, and the headers that come with it.
#[tokio::test]
async fn a_client_connects() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;

    let connected = agent.ask("initialize", &hello("2025-11-25")).await;

    assert_eq!(connected.status, 200, "{}", connected.text);
    assert_eq!(connected.header("content-type"), Some("application/json"));
    // No session: the next request can reach a server that has been restarted since.
    assert_eq!(connected.header("mcp-session-id"), None);
    assert_eq!(connected.header("x-rollcall"), Some("1"));
    assert_json_snapshot!(in_order(connected.json_without(&["version"])));
}

/// The server answers with the version that the client asks for, or the newest it knows that
/// begins with a handshake.
#[rstest]
#[case("2024-11-05", "2024-11-05")]
#[case("2025-03-26", "2025-03-26")]
#[case("2025-06-18", "2025-06-18")]
#[case("2025-11-25", "2025-11-25")]
#[case("1999-01-01", "2025-11-25")]
#[tokio::test]
async fn they_agree_on_a_version(#[case] asked: &str, #[case] agreed: &str) {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;

    let result = agent.result("initialize", &hello(asked)).await;

    assert_eq!(result["protocolVersion"], agreed);
    // A client sends the version with each request from then on.
    let request = post(&server, &message("tools/list", &json!({})));
    let request = request.header("MCP-Protocol-Version", agreed);
    let listed = send(request.bearer_auth(&agent.token)).await;
    assert_eq!(listed.status, 200, "{}", listed.text);
}

/// The newest version has no handshake: each request says who asks.
#[tokio::test]
async fn a_client_of_the_newest_version_needs_no_handshake() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;
    let ask = async |method: &str, name: Option<&str>, mut params: Value| {
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "1"},
        });
        let request = post(&server, &message(method, &params));
        let request = request.header("MCP-Protocol-Version", "2026-07-28");
        let mut request = request.header("Mcp-Method", method);
        if let Some(name) = name {
            request = request.header("Mcp-Name", name);
        }
        send(request.bearer_auth(&agent.token)).await
    };

    let discovered = ask("server/discover", None, json!({})).await;
    let listed = ask("tools/list", None, json!({})).await;
    let call = json!({"name": "stock_lookup", "arguments": {"query": "black"}});
    let called = ask("tools/call", Some("stock_lookup"), call).await;

    assert_json_snapshot!(in_order(discovered.json_without(&["version"])));
    assert_eq!(listed.status, 200, "{}", listed.text);
    let listed = listed.json();
    assert_eq!(listed["result"]["tools"], json!(agent.offered().await));
    // Every answer says who gives it.
    let name = &discovered.json()["result"]["_meta"];
    assert_eq!(listed["result"]["_meta"], *name);
    assert_json_snapshot!(in_order(called.json_without(&["version"])));
}

/// What a client says without waiting for an answer.
#[tokio::test]
async fn a_notification_is_accepted() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;

    let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let answer = send(post(&server, &initialized).bearer_auth(&agent.token)).await;

    assert_eq!((answer.status, answer.text.as_str()), (202, ""));
}

#[tokio::test]
async fn a_call_without_arguments_is_one_with_none() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;

    let call = json!({"name": "shopping_list"});
    let result = agent.result("tools/call", &call).await;

    assert_eq!(result["isError"], false, "{result}");
}

/// Requests that an MCP client doesn't send, and how each is turned down: the status and, for a
/// message, the number of the JSON-RPC error. The sentence is the library's.
#[tokio::test]
async fn what_is_not_a_good_request_is_refused() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;
    let asked = |method: Method| {
        let request = server.request(method, MCP).bearer_auth(&agent.token);
        request.header("Accept", "application/json, text/event-stream")
    };
    let sent = |body: &str| {
        let request = asked(Method::POST).header("Content-Type", "application/json");
        request.body(body.to_owned())
    };
    let list = message("tools/list", &json!({})).to_string();
    let cases: [(&str, RequestBuilder); 11] = [
        ("PUT", asked(Method::PUT)),
        ("DELETE, to end a session", asked(Method::DELETE)),
        ("no Content-Type", asked(Method::POST).body(list.clone())),
        (
            "text",
            asked(Method::POST)
                .header("Content-Type", "text/plain")
                .body(list.clone()),
        ),
        ("not JSON", sent("{")),
        (
            "JSON that is no message",
            sent(r#"{"method": "tools/list"}"#),
        ),
        ("several messages", sent(&format!("[{list}]"))),
        (
            "an unknown method",
            sent(&message("tools/drop", &json!({})).to_string()),
        ),
        (
            "a method that the server doesn't have",
            sent(&message("prompts/list", &json!({})).to_string()),
        ),
        (
            "a call of nothing",
            sent(&message("tools/call", &json!({})).to_string()),
        ),
        (
            "an unknown version",
            sent(&list).header("MCP-Protocol-Version", "1999-01-01"),
        ),
    ];

    let mut said = String::new();
    for (what, request) in cases {
        let answer = send(request).await;
        let body: Value = serde_json::from_str(&answer.text).unwrap_or_default();
        said += &format!("{what}: {} {}\n", answer.status, body["error"]["code"]);
    }

    assert_snapshot!(said);
}

#[tokio::test]
async fn a_ping_is_answered() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;

    assert_eq!(agent.result("ping", &json!({})).await, json!({}));
}

/// An MCP client accepts both kinds of answer, but a script may say less. It gets JSON.
#[tokio::test]
async fn a_client_that_takes_json_is_answered() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;
    let ask = async |accept: Option<&str>| {
        let request = server.request(Method::POST, MCP).bearer_auth(&agent.token);
        let request = request.json(&message("ping", &json!({})));
        send(match accept {
            Some(accept) => request.header("Accept", accept),
            None => request,
        })
        .await
    };

    for accept in [
        None,
        Some("*/*"),
        Some("application/json"),
        Some("application/*"),
        Some("text/event-stream, application/json;q=0.5"),
    ] {
        let answer = ask(accept).await;
        assert_eq!(answer.status, 200, "{accept:?}: {}", answer.text);
        assert_eq!(answer.header("content-type"), Some("application/json"));
    }
    for accept in ["text/html", "text/event-stream"] {
        assert_eq!(ask(Some(accept)).await.status, 406, "{accept}");
    }
}

/// The server may be asked for under any name that it has on the network, and the token is what
/// keeps other sites out.
#[tokio::test]
async fn any_host_and_origin_is_accepted() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;

    let request = post(&server, &message("ping", &json!({}))).bearer_auth(&agent.token);
    let request = request.header("Host", "rollcall.lan:8000");
    let answer = send(request.header("Origin", "https://example.com")).await;

    assert_eq!(answer.status, 200, "{}", answer.text);
}

#[tokio::test]
async fn a_body_that_is_too_large_is_refused() {
    let server = Server::start();
    let agent = Agent::new(&server, "viewer").await;
    let call =
        |length: usize| json!({"name": "stock_lookup", "arguments": {"query": "a".repeat(length)}});

    let fits = agent.ask("tools/call", &call(15_000)).await;
    let refused = agent.ask("tools/call", &call(17_000)).await;

    assert_eq!(fits.status, 200, "{}", fits.text);
    assert_snapshot!(refused.summary());
}
