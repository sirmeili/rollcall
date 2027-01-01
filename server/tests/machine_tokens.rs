//! Machine tokens, `/api/v1/tokens`: made on the Settings page for Home Assistant and scripts,
//! shown once, and refused once revoked. What a token may do is in reading.rs and writing.rs.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::{cookie, hash};
use support::server::Server;

const TOKENS: &str = "/api/v1/tokens";
const ADMIN_TOKEN: &str = "an-admin-token";
const TIMES: [&str; 2] = ["created_at", "last_used_at"];

async fn make(server: &Server, maker: &str, name: &str, role: &str) -> Answer {
    let request = server.request(Method::POST, TOKENS).bearer_auth(maker);
    send(request.json(&json!({"name": name, "role": role}))).await
}

async fn list(server: &Server, token: &str) -> Answer {
    send(server.get(TOKENS).bearer_auth(token)).await
}

async fn revoke(server: &Server, revoker: &str, id: &Value) -> Answer {
    let path = format!("{TOKENS}/{id}");
    let request = server.request(Method::DELETE, &path);
    send(request.bearer_auth(revoker)).await
}

#[tokio::test]
async fn a_new_token_is_shown_once_and_stored_hashed() {
    let server = Server::start();
    let session = server.session("admin").await;

    let request = server.write(Method::POST, TOKENS, &session);
    let body = json!({"name": "\u{a0} Home Assistant ", "role": "editor"});
    let made = send(request.json(&body)).await;

    assert_eq!(made.status, 201);
    assert_json_snapshot!(made.json_without(&["created_at", "token"]));
    let token = made.json()["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("rcm_"), "{token}");
    assert_eq!(token.len(), "rcm_".len() + 43);
    let stored = "SELECT token_hash FROM machine_token";
    assert_eq!(server.value(stored).await, Some(hash(&token)));
    let read = send(server.get("/api/v1/spools").bearer_auth(&token)).await;
    assert_eq!(read.status, 200);

    let listed = send(server.get(TOKENS).header("Cookie", cookie(&session))).await;
    assert_eq!(listed.status, 200);
    assert_json_snapshot!(listed.json_without(&TIMES));
    let log = server.program.log();
    assert!(!log.contains(&token) && !log.contains(&hash(&token)));
}

/// By a person, by an Admin's machine token, also once that is revoked, or by neither.
#[tokio::test]
async fn the_list_names_who_made_each_token_and_shows_those_in_use_first() {
    let server = Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]);
    let agent = make(&server, ADMIN_TOKEN, "Agent", "admin").await.json();
    let agents_token = agent["token"].as_str().unwrap();
    make(&server, agents_token, "Garage", "viewer").await;
    let old = make(&server, ADMIN_TOKEN, "Old", "viewer").await.json();
    make(&server, ADMIN_TOKEN, "New", "viewer").await;

    for id in [&old["id"], &agent["id"]] {
        let revoked = revoke(&server, ADMIN_TOKEN, id).await;
        assert_eq!(revoked.status, 204);
    }

    let listed = list(&server, ADMIN_TOKEN).await;
    assert_json_snapshot!(listed.json_without(&TIMES));
}

#[tokio::test]
async fn a_revoked_token_is_refused_at_once() {
    let server = Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]);
    let made = make(&server, ADMIN_TOKEN, "Agent", "admin").await.json();
    let token = made["token"].as_str().unwrap();
    let revoked_at = "SELECT revoked_at FROM machine_token";

    // It may revoke itself.
    let revoked = revoke(&server, token, &made["id"]).await;

    assert_snapshot!(revoked.summary());
    assert_eq!(list(&server, token).await.status, 401);
    let first = server.value(revoked_at).await;
    assert!(first.is_some());
    // Again, it keeps the first time.
    let again = revoke(&server, ADMIN_TOKEN, &made["id"]).await;
    assert_eq!(again.status, 204);
    assert_eq!(server.value(revoked_at).await, first);
}

#[tokio::test]
async fn an_unknown_token_is_not_found() {
    let server = Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]);

    let unknown = revoke(&server, ADMIN_TOKEN, &json!(99)).await;
    assert_eq!(unknown.status, 404);
    assert_eq!(unknown.text, r#"{"detail":"no such token"}"#);

    let request = server.request(Method::DELETE, "/api/v1/tokens/abc");
    let not_a_number = send(request.bearer_auth(ADMIN_TOKEN)).await;
    assert_eq!(not_a_number.status, 422);
    assert_snapshot!(not_a_number.text);
}
