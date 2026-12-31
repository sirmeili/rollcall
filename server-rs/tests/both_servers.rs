//! While the server moves, two programs share the sessions, tokens and users (ADR-0034). What
//! changes through one counts at once in the other. The shopping list is read from the Python server
//! until it moves; then another route takes their place here, until none is left.

mod support;

use std::time::Duration;

use reqwest::Method;
use serde_json::json;
use support::answer::send;
use support::callers::{PASSWORD, cookie, session_in, time_from_now};
use support::server::Server;

/// A route of each server that a Viewer may read.
const IN_RUST: &str = "/api/v1/spools";
const IN_PYTHON: &str = "/api/v1/shopping-list";
const ADMIN_TOKEN: &str = "an-admin-token";

async fn with_session(server: &Server, session: &str) -> [u16; 2] {
    let read = async |path| {
        send(server.get(path).header("Cookie", cookie(session)))
            .await
            .status
    };
    [read(IN_RUST).await, read(IN_PYTHON).await]
}

async fn with_token(server: &Server, token: &str) -> [u16; 2] {
    let read = async |path| send(server.get(path).bearer_auth(token)).await.status;
    [read(IN_RUST).await, read(IN_PYTHON).await]
}

#[tokio::test]
async fn both_know_a_session_until_it_ends() {
    let server = Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]);
    let here = server.signed_in("alice", "viewer").await;
    let elsewhere = session_in(&server.sign_in("alice", PASSWORD).await);
    let third = session_in(&server.sign_in("alice", PASSWORD).await);
    for session in [&here, &elsewhere, &third] {
        assert_eq!(with_session(&server, session).await, [200, 200]);
    }

    send(server.write(Method::POST, "/api/v1/auth/logout", &third)).await;
    assert_eq!(with_session(&server, &third).await, [401, 401]);

    let passwords = json!({"current_password": PASSWORD, "new_password": "a brand new passphrase"});
    let change = server.write(Method::POST, "/api/v1/auth/password", &here);
    assert_eq!(send(change.json(&passwords)).await.status, 204);
    assert_eq!(with_session(&server, &here).await, [200, 200]);
    assert_eq!(with_session(&server, &elsewhere).await, [401, 401]);

    let disable = server.request(Method::PATCH, "/api/v1/users/1");
    let disable = disable.bearer_auth(ADMIN_TOKEN);
    assert_eq!(
        send(disable.json(&json!({"disabled": true}))).await.status,
        200
    );
    assert_eq!(with_session(&server, &here).await, [401, 401]);
}

#[tokio::test]
async fn both_know_a_machine_token_until_it_is_revoked() {
    let server = Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]);
    let make = server.request(Method::POST, "/api/v1/tokens");
    let make = make.json(&json!({"name": "HA", "role": "viewer"}));
    let made = send(make.bearer_auth(ADMIN_TOKEN)).await.json();
    let token = made["token"].as_str().unwrap();
    assert_eq!(with_token(&server, token).await, [200, 200]);

    let path = format!("/api/v1/tokens/{}", made["id"]);
    let revoke = server.request(Method::DELETE, &path);
    assert_eq!(send(revoke.bearer_auth(ADMIN_TOKEN)).await.status, 204);

    assert_eq!(with_token(&server, token).await, [401, 401]);
}

/// A use that one saved is recent enough for the other.
#[tokio::test]
async fn both_save_the_last_use_as_one() {
    let server = Server::start();
    let token = server.machine_token("viewer").await;
    let session = server.session("viewer").await;
    let last_used = "SELECT last_used_at || ' ' || last_seen_at FROM machine_token, session";

    for [first, second] in [[IN_RUST, IN_PYTHON], [IN_PYTHON, IN_RUST]] {
        let past = time_from_now("-10 minutes");
        server
            .sql(&format!(
                "UPDATE machine_token SET last_used_at = {past};
                 UPDATE session SET last_seen_at = {past}"
            ))
            .await;
        let old = server.value(last_used).await;
        send(server.get(first).bearer_auth(&token)).await;
        send(server.get(first).header("Cookie", cookie(&session))).await;
        let saved = server.value(last_used).await;
        assert_ne!(saved, old, "{first}");
        send(server.get(second).bearer_auth(&token)).await;
        send(server.get(second).header("Cookie", cookie(&session))).await;
        assert_eq!(server.value(last_used).await, saved, "{first}");
    }
}

/// `rc-admin` is still Python's. A user it makes signs in, and one made here is known to it.
#[tokio::test]
async fn rc_admin_makes_users_who_can_sign_in() {
    let server = Server::start();
    let database = server.program.folder.path().join("rollcall.db");
    let rc_admin = |arguments: &[&str], password: &str| {
        // The password is prompted for, so the commands are run with an answer in its place.
        let code = "import sys\nfrom rollcall.admin_cli import main\n\
                    sys.exit(main(sys.argv[2:], prompt=lambda _: sys.argv[1]))";
        let output = std::process::Command::new("python")
            .args(["-c", code, password])
            .args(arguments)
            .current_dir(server.program.folder.path())
            .env("DATABASE_URL", format!("sqlite:///{}", database.display()))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    };

    rc_admin(
        &["create-user", "alice", "--role", "admin"],
        "made by rc-admin",
    );
    let signed_in = server.sign_in("alice", "made by rc-admin").await;
    assert_eq!(signed_in.status, 200);
    let session = session_in(&signed_in);
    let add = server.write(Method::POST, "/api/v1/users", &session);
    let bob = json!({"username": "bob", "password": PASSWORD, "role": "viewer"});
    assert_eq!(send(add.json(&bob)).await.status, 201);

    rc_admin(&["reset-password", "bob"], "reset by rc-admin");
    assert_eq!(server.sign_in("bob", PASSWORD).await.status, 401);
    assert_eq!(server.sign_in("bob", "reset by rc-admin").await.status, 200);
}

/// Both write at the same time. Each takes SQLite's write lock before it reads, so neither is
/// told that the database is locked.
#[tokio::test]
async fn both_write_at_the_same_time() {
    let server = Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)]);
    let session = server.session("admin").await;
    let product = "INSERT INTO product (id, filament_type, color_rgba, display_name,
                                        low_stock_threshold, provisional, created_at)
                   VALUES (1, 'PLA', '000000FF', 'PLA', 0, 0, '2026-11-01 08:00:00.000000')";
    server.sql(product).await;

    let users = async {
        for number in 0..40 {
            let path = "/api/v1/users/1";
            let body = json!({"email": format!("a{number}@example.com")});
            let request = server.write(Method::PATCH, path, &session);
            assert_eq!(send(request.json(&body)).await.status, 200);
        }
    };
    let tokens = async {
        for number in 0..40 {
            let body = json!({"name": format!("{number}"), "role": "viewer"});
            let request = server.request(Method::POST, "/api/v1/tokens");
            let request = request.bearer_auth(ADMIN_TOKEN).json(&body);
            assert_eq!(send(request).await.status, 201);
        }
    };
    let spools = async {
        for _ in 0..40 {
            let request = server.write(Method::POST, IN_RUST, &session);
            let status = send(request.json(&json!({"product_id": 1}))).await.status;
            assert_eq!(status, 201);
        }
    };
    let reasons = async {
        for _ in 0..40 {
            let path = format!("{IN_PYTHON}/hand-reasons");
            let request = server.write(Method::POST, &path, &session);
            let reason = json!({"product_id": 1, "spools": 1});
            let status = send(request.json(&reason)).await.status;
            assert!(status == 200 || status == 409, "{status}");
        }
    };
    tokio::join!(users, tokens, spools, reasons);

    assert!(!server.program.log().contains("database is locked"));
    assert_eq!(server.count("SELECT count(*) FROM machine_token").await, 40);
    assert_eq!(server.count("SELECT count(*) FROM spool").await, 40);
}

/// More sign-ins than Rust has connections to the database, all waiting for the other server to
/// finish writing. Then each needs only the connection it has, so none waits for another's.
#[tokio::test]
async fn sign_ins_wait_for_their_turn_to_write() {
    let server = Server::start();
    server.user("alice", "viewer").await;
    let mut other = server.database().await;
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut other)
        .await
        .unwrap();

    let sign_ins = async {
        let sign_in = || server.sign_in("alice", PASSWORD);
        tokio::join!(
            sign_in(),
            sign_in(),
            sign_in(),
            sign_in(),
            sign_in(),
            sign_in()
        )
    };
    let other_write = async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        sqlx::query("COMMIT").execute(&mut other).await.unwrap();
    };
    let (answers, ()) = tokio::join!(sign_ins, other_write);

    let (a, b, c, d, e, f) = answers;
    for answer in [a, b, c, d, e, f] {
        assert_eq!(answer.status, 200, "{}", answer.text);
    }
}
