//! Managing accounts, `/api/v1/users`: for Admins only, and there is always an active Admin.
//! Who may write, and how a body is checked, is in writing.rs.

mod support;

use insta::assert_json_snapshot;
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::{PASSWORD, WRITES, cookie, session_in};
use support::server::Server;

const USERS: &str = "/api/v1/users";
const TIMES: [&str; 2] = ["created_at", "last_login_at"];

/// A server with a signed-in Admin named `boss`.
struct Office {
    server: Server,
    boss: String,
}

impl Office {
    async fn open() -> Self {
        let server = Server::start();
        let boss = server.signed_in("boss", "admin").await;
        Self { server, boss }
    }

    async fn add(&self, body: &Value) -> Answer {
        let request = self.server.write(Method::POST, USERS, &self.boss);
        send(request.json(body)).await
    }

    async fn change(&self, id: i64, body: &Value) -> Answer {
        let path = format!("{USERS}/{id}");
        let request = self.server.write(Method::PATCH, &path, &self.boss);
        send(request.json(body)).await
    }

    async fn list(&self) -> Answer {
        let request = self.server.get(USERS);
        send(request.header("Cookie", cookie(&self.boss))).await
    }
}

fn new(name: &str) -> Value {
    json!({"username": name, "password": "bobs long password", "role": "viewer"})
}

fn detail(answer: &Answer) -> String {
    answer.json()["detail"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn an_admin_adds_and_lists_users() {
    let office = Office::open().await;

    let added = office.add(&new(" Bob ")).await;

    assert_eq!(added.status, 201);
    assert_json_snapshot!(added.json_without(&TIMES));
    let listed = office.list().await;
    assert_eq!(listed.status, 200);
    assert_json_snapshot!(listed.json_without(&TIMES));
    let signed_in = office.server.sign_in("bob", "bobs long password").await;
    assert_eq!(signed_in.status, 200);
    let stored = "SELECT password_hash FROM user WHERE username = 'bob'";
    let stored = office.server.value(stored).await.unwrap();
    assert!(
        stored.starts_with("$argon2id$v=19$m=65536,t=3,p=4$"),
        "{stored}"
    );
    assert!(!office.server.program.log().contains("bobs long password"));
}

/// Tokens act as an Admin too. A user may be a Requester whatever their role.
#[tokio::test]
async fn a_requester_may_have_any_role() {
    let server = Server::start_with(&[("ADMIN_TOKEN", "an-admin-token")]);
    let machine = server.machine_token("admin").await;

    for (token, role) in [
        ("an-admin-token", "viewer"),
        (&machine, "editor"),
        (&machine, "admin"),
    ] {
        let mut body = new(&format!("the-{role}"));
        body["role"] = json!(role);
        body["requester"] = json!(true);
        let request = server.request(Method::POST, USERS).bearer_auth(token);
        let added = send(request.json(&body)).await;
        assert_eq!(added.status, 201, "{role}");
        assert_eq!(added.json()["role"], role);
        assert_eq!(added.json()["requester"], true);
    }
}

#[tokio::test]
async fn a_username_is_taken_in_any_case() {
    let office = Office::open().await;
    office.add(&new("bob")).await;
    // Before the password is looked at.
    let mut again = new(" BOB ");
    again["password"] = json!("short");

    let answer = office.add(&again).await;

    assert_eq!(answer.status, 409);
    assert_eq!(detail(&answer), "that username is taken");
}

#[tokio::test]
async fn a_new_user_must_follow_the_rules() {
    let office = Office::open().await;
    for name in ["abc", "a.b_c-d", "0ab", &"x".repeat(32), "\u{212a}elvin"] {
        assert_eq!(office.add(&new(name)).await.status, 201, "{name}");
    }

    let long = "x".repeat(33);
    for name in [
        "ab", &long, "_alice", "-ab", "al ice", "alice!", "ålice", "ab\u{0}c",
    ] {
        let answer = office.add(&new(name)).await;
        assert_eq!(answer.status, 422, "{name:?}");
        let rule = "usernames are 3 to 32 characters: letters, digits, '.', '_' or '-', \
                    starting with a letter or digit";
        assert_eq!(detail(&answer), rule);
    }
    let mut short = new("carol");
    short["password"] = json!("elevenchars");
    let answer = office.add(&short).await;
    assert_eq!(answer.status, 422);
    assert_eq!(detail(&answer), "passwords must be 12 to 256 characters");
    assert_eq!(
        office.server.count("SELECT count(*) FROM user").await,
        1 + 5
    );
}

#[tokio::test]
async fn an_admin_changes_only_what_is_given() {
    let office = Office::open().await;
    let bob = office.server.user("bob", "viewer").await;

    let changed = json!({"role": "editor", "requester": true, "email": " bob@example.com "});
    let changed = office.change(bob, &changed).await;

    assert_eq!(changed.status, 200);
    assert_json_snapshot!(changed.json_without(&TIMES));
    // Left out, or null for all but the address, a field stays as it is.
    let nulls = json!({"role": null, "requester": null, "disabled": null, "password": null});
    for body in [json!({}), nulls] {
        assert_eq!(office.change(bob, &body).await.text, changed.text);
    }
    let cleared = office.change(bob, &json!({"email": null})).await;
    assert_eq!(cleared.json()["email"], Value::Null);
    let no_longer = office.change(bob, &json!({"requester": false})).await;
    assert_eq!(no_longer.json()["requester"], false);
    assert_eq!(no_longer.json()["role"], "editor");
}

#[tokio::test]
async fn disabling_a_user_signs_them_out_everywhere() {
    let office = Office::open().await;
    let server = &office.server;
    let bob = server.signed_in("bob", "editor").await;
    let id = server
        .count("SELECT id FROM user WHERE username = 'bob'")
        .await;
    let disabled_at = "SELECT disabled_at FROM user WHERE username = 'bob'";

    let disabled = office.change(id, &json!({"disabled": true})).await;

    assert_eq!(disabled.json()["disabled"], true);
    assert_eq!(server.me(&bob).await.status, 401);
    let left = "SELECT group_concat(username) FROM session JOIN user ON user.id = user_id";
    assert_eq!(server.value(left).await.as_deref(), Some("boss"));
    assert_eq!(server.sign_in("bob", PASSWORD).await.status, 401);
    // Again, it keeps the first time.
    let first = server.value(disabled_at).await;
    office.change(id, &json!({"disabled": true})).await;
    assert_eq!(server.value(disabled_at).await, first);

    let enabled = office.change(id, &json!({"disabled": false})).await;
    assert_eq!(enabled.json()["disabled"], false);
    assert_eq!(server.sign_in("bob", PASSWORD).await.status, 200);
}

#[tokio::test]
async fn resetting_a_password_signs_the_user_out_everywhere() {
    let office = Office::open().await;
    let server = &office.server;
    let bob = server.signed_in("bob", "editor").await;
    let bobs_id = "SELECT id FROM user WHERE username = 'bob'";
    let id = server.count(bobs_id).await;

    let short = office.change(id, &json!({"password": "short"})).await;
    assert_eq!(short.status, 422);
    assert_eq!(server.me(&bob).await.status, 200);
    let reset = office
        .change(id, &json!({"password": "a fresh password"}))
        .await;

    assert_eq!(reset.status, 200);
    assert_eq!(server.me(&bob).await.status, 401);
    assert_eq!(server.me(&office.boss).await.status, 200);
    assert_eq!(server.sign_in("bob", PASSWORD).await.status, 401);
    assert_eq!(server.sign_in("bob", "a fresh password").await.status, 200);
}

/// The first mistake found is told, and nothing is changed.
#[tokio::test]
async fn a_change_is_made_whole_or_not_at_all() {
    let office = Office::open().await;
    let bob = office.server.signed_in("bob", "editor").await;
    let id = office
        .server
        .count("SELECT id FROM user WHERE username = 'bob'")
        .await;

    let body = json!({"role": "viewer", "email": "bob@example.com", "password": "short"});
    let password = office.change(id, &body).await;
    let body = json!({"role": "viewer", "email": "bob", "password": "short"});
    let email = office.change(id, &body).await;

    assert_eq!(
        (password.status, detail(&password)),
        (422, "passwords must be 12 to 256 characters".to_owned())
    );
    let rule = "use an email address like name@example.com, at most 254 characters";
    assert_eq!((email.status, detail(&email)), (422, rule.to_owned()));
    let me = office.server.me(&bob).await.json();
    assert_eq!(
        (&me["role"], &me["email"]),
        (&json!("editor"), &json!(null))
    );
}

#[tokio::test]
async fn the_last_active_admin_stays() {
    let office = Office::open().await;
    let boss = office
        .server
        .count("SELECT id FROM user WHERE username = 'boss'")
        .await;
    let other = office.server.user("other", "admin").await;
    // An Admin who is disabled doesn't count, and may lose the role.
    office.change(other, &json!({"disabled": true})).await;

    for change in [
        json!({"role": "editor"}),
        json!({"role": "viewer", "password": "short"}),
        json!({"disabled": true}),
    ] {
        let answer = office.change(boss, &change).await;
        assert_eq!(answer.status, 409, "{change}");
        assert_eq!(detail(&answer), "cannot remove the last active admin");
    }
    let still = json!({"role": "admin", "disabled": false});
    assert_eq!(office.change(boss, &still).await.status, 200);

    office.change(other, &json!({"disabled": false})).await;
    let demoted = office.change(boss, &json!({"role": "editor"})).await;
    assert_eq!(demoted.json()["role"], "editor");
    // At once.
    assert_eq!(office.list().await.status, 403);
}

#[tokio::test]
async fn an_unknown_user_is_not_found() {
    let office = Office::open().await;

    for id in [0, -1, 99] {
        let answer = office.change(id, &json!({"password": "short"})).await;
        assert_eq!(answer.status, 404, "{id}");
        assert_eq!(answer.text, r#"{"detail":"no such user"}"#);
    }
}

/// Two Admins who demote each other at the same moment must not both succeed.
#[tokio::test]
async fn two_admins_can_not_demote_each_other_at_once() {
    let office = Office::open().await;
    let server = &office.server;
    server.user("other", "admin").await;
    let other = session_in(&server.sign_in("other", PASSWORD).await);
    let demote = |id: i64, session: &str| {
        let path = format!("{USERS}/{id}");
        let request = server.request(Method::PATCH, &path);
        let request = request.header("Cookie", cookie(session));
        send(
            request
                .header(WRITES.0, WRITES.1)
                .json(&json!({"role": "viewer"})),
        )
    };

    for _ in 0..10 {
        server.sql("UPDATE user SET role = 'admin'").await;
        let (first, second) = tokio::join!(demote(2, &office.boss), demote(1, &other));
        let admins = "SELECT count(*) FROM user WHERE role = 'admin'";
        let statuses = (first.status, second.status);
        assert_eq!(server.count(admins).await, 1, "{statuses:?}");
    }
}
