//! While the server moves, two programs share the sessions, tokens and users (ADR-0034). What
//! changes through one counts at once in the other. The printers are read from the Python server until
//! they move; then another route takes their place here, until none is left.

mod support;

use std::fs;
use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::{PASSWORD, cookie, session_in, time_from_now};
use support::fake_mail::{FakeMail, PASSWORD as MAIL_PASSWORD, REFUSAL, Refuse, USER};
use support::fake_push::{FakePush, Reply};
use support::phones::WebPushPhone;
use support::program;
use support::server::Server;
use support::service_account::{PROJECT, ServiceAccount};

/// A route of each server. Only Admins may read the printers.
const IN_RUST: &str = "/api/v1/spools";
const IN_PYTHON: &str = "/api/v1/printers";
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
    // The last Admin can't be disabled, so alice isn't the last.
    let here = server.signed_in("alice", "admin").await;
    server.user("boss", "admin").await;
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
    let make = make.json(&json!({"name": "HA", "role": "admin"}));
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
    let token = server.machine_token("admin").await;
    let session = server.session("admin").await;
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
    // Without an access code, the Python server doesn't connect to it.
    let printer = "INSERT INTO printer (id, name, serial, host, port)
                   VALUES (1, 'P1S', 'S1', '127.0.0.1', 8883)";
    server.sql(printer).await;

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
    let printers = async {
        for number in 0..40 {
            let path = format!("{IN_PYTHON}/1");
            let request = server.write(Method::PATCH, &path, &session);
            let name = json!({"name": format!("P{number}")});
            assert_eq!(send(request.json(&name)).await.status, 200);
        }
    };
    tokio::join!(users, tokens, spools, printers);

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

// --- Settings ----------------------------------------------------------------------------------

/// Save settings in the app.
async fn save(server: &Server, group: &str, values: Value) -> Answer {
    let request = server.request(Method::PUT, &format!("/api/v1/settings/{group}"));
    let request = request.bearer_auth(program::ADMIN_TOKEN);
    let saved = send(request.json(&json!({"values": values}))).await;
    assert_eq!(saved.status, 200, "{}", saved.text);
    saved
}

/// The Python server reads a setting each time it needs it, so none has to be told to it.
#[tokio::test]
async fn python_uses_the_settings_that_are_saved() {
    let server = Server::start();
    let agent = server.machine_token("viewer").await;

    let store = json!({"store_address": "https://eu.store.bambulab.com/"});
    save(&server, "catalog", store).await;

    // An MCP client asks for a color of the catalog.
    let search = json!({"name": "catalog_search", "arguments": {"query": "jade"}});
    let search = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": search});
    let request = server.request(Method::POST, "/mcp").bearer_auth(agent);
    let request = request.header("Accept", "application/json, text/event-stream");
    let found = send(request.json(&search)).await.json();
    let found = &found["result"]["structuredContent"]["result"];
    assert_eq!(found["store_address"], "https://eu.store.bambulab.com");
}

/// So does a route that has moved.
#[tokio::test]
async fn a_phone_gets_the_settings_that_are_saved() {
    let server = Server::start();
    server.store_device_token("rcd_phone").await;
    let session = cookie(&server.session("admin").await);
    let provisioning = async || {
        let request = server.get("/api/v1/devices/provisioning");
        send(request.bearer_auth("rcd_phone")).await
    };
    let id = "0123456789abcdef.access";
    let secret = "a1".repeat(16);
    let firebase = ServiceAccount::new();
    let firebase: Value = (firebase.settings().into_iter())
        .map(|(name, value)| (name.to_lowercase(), json!(value)))
        .collect();
    assert_eq!(provisioning().await.status, 503);

    save(&server, "general", json!({"currency": "eur"})).await;
    let access = json!({"cf_access_client_id": id, "cf_access_client_secret": secret});
    save(&server, "scanners", access).await;
    save(&server, "scanners", json!({"bambu_kdf_salt": "00ff"})).await;
    save(&server, "phone-notifications", firebase).await;

    let provisioning = provisioning().await.json();
    assert_eq!(provisioning["currency"], "EUR");
    assert_eq!(provisioning["kdf_salt"], "00FF");
    let access = json!({"client_id": id, "client_secret": secret});
    assert_eq!(provisioning["access"], access);
    let push = server.get("/api/v1/push/config").header("Cookie", session);
    let push = send(push).await.json();
    assert_eq!(push["firebase"]["project_id"], PROJECT);
}

/// The Home Assistant settings are still the Python server's, which starts its links again when
/// one changes.
#[tokio::test]
async fn saving_home_assistant_s_settings_starts_its_links_again() {
    let server = Server::start();
    let session = server.session("admin").await;
    let events =
        async || send(server.get("/api/v1/health")).await.json()["home_assistant"]["events"].take();
    assert_eq!(events().await, "off");

    let token = "a-home-assistant-token";
    let values = json!({"ha_url": "http://127.0.0.1:9", "ha_token": token});
    let saved = save(&server, "home-assistant", values).await;
    assert!(!saved.text.contains(token), "{}", saved.text);
    assert_eq!(events().await, "ready");
    let group = server.get("/api/v1/settings/home-assistant");
    let group = send(group.header("Cookie", cookie(&session))).await;
    assert_eq!(group.text, saved.text);

    let test = server.write(
        Method::POST,
        "/api/v1/settings/home-assistant/test",
        &session,
    );
    let test = send(test.json(&json!({}))).await.json();
    assert_eq!(test, json!({"mqtt": "off", "events": "unreachable"}));

    let reset = "/api/v1/settings/home-assistant/ha_url";
    let reset = send(server.write(Method::DELETE, reset, &session)).await;
    assert_eq!(reset.status, 204);
    assert_eq!(events().await, "off");
}

/// A request of the viewer that is done, so photos can be added to it.
async fn done_request(server: &Server) {
    server
        .sql(
            "INSERT INTO print_request (requester_id, title, notes, quantity, priority, status,
                                        job_count, created_at, updated_at)
             SELECT id, 'A lamp', 'In the box.', 1, 'normal', 'done', 1,
                    '2026-11-01 08:00:00.000000', '2026-11-01 08:00:00.000000'
             FROM user WHERE username = 'viewer'",
        )
        .await;
}

/// Python's part: `admin` adds a photo to that request.
async fn add_photo(server: &Server, admin: &str, number: u8) {
    let files = server.program.folder.path().join("request-files");
    fs::create_dir_all(&files).unwrap();
    fs::write(files.join(format!("email-{number}.jpg")), "a photo").unwrap();
    let id = format!("{number}1111111-1111-4111-8111-111111111111");
    let stored = id.replace('-', "");
    server
        .sql(&format!(
            "INSERT INTO request_photo (id, stored_name, email_stored_name, uploaded_by,
                                        uploaded_at, file_name)
             SELECT '{stored}', 'full-{number}.jpg', 'email-{number}.jpg', id,
                    '2026-11-01 08:00:00.000000', 'photo.jpg'
             FROM user WHERE username = 'admin'"
        ))
        .await;
    let request = server.write(Method::POST, "/api/v1/requests/1/photos", admin);
    let added = send(request.json(&json!({"photo_ids": [id]}))).await;
    assert_eq!(added.status, 200, "{}", added.text);
}

/// Both send email while some notifications are the Python server's, and Settings shows the last
/// one of either.
#[tokio::test]
async fn both_send_email_with_the_saved_settings() {
    let mail = FakeMail::start();
    let server = Server::start();
    server.sql(include_str!("seeds/stock.sql")).await;
    server.sql("DELETE FROM user WHERE id = 90").await;
    let boss = server.session("admin").await;
    server.session("viewer").await;
    server
        .sql("UPDATE user SET email = username || '@example.com'")
        .await;
    done_request(&server).await;
    let status = async || {
        let request = server.get("/api/v1/settings/email/status");
        send(request.header("Cookie", cookie(&boss))).await.json()
    };
    let mut settings = json!({});
    for (name, value) in mail.settings() {
        settings[name.to_lowercase()] = json!(value);
    }
    settings["public_url"] = json!("https://rollcall.example.com");
    save(&server, "email", settings).await;
    assert_eq!(status().await["on"], true);

    // Python's: the requester is told of a new photo.
    add_photo(&server, &boss, 1).await;
    let [email] = mail.wait_for().await;
    let login = Some((USER.to_owned(), MAIL_PASSWORD.to_owned()));
    assert_eq!(email.login, login);
    assert!(email.raw.contains("https://rollcall.example.com/"));
    let mut sent = status().await;
    while sent["last_success"].is_null() {
        tokio::time::sleep(Duration::from_millis(20)).await;
        sent = status().await;
    }
    assert_eq!(sent["last_failure"], Value::Null);

    // The later one counts.
    let test = async || {
        let test = server.write(Method::POST, "/api/v1/settings/email/test", &boss);
        send(test).await.json()
    };
    assert_eq!(test().await["ok"], true);
    let later = status().await["last_success"].clone();
    assert!(later.as_str() > sent["last_success"].as_str(), "{later}");
    mail.refuse(Refuse::Login, 1);
    add_photo(&server, &boss, 2).await;
    let mut failed = status().await;
    while failed["last_failure"].is_null() {
        tokio::time::sleep(Duration::from_millis(20)).await;
        failed = status().await;
    }
    assert_eq!(failed["last_success"], later);
    let refused = "The mail server refused the user name or password.";
    assert_eq!(failed["last_failure"]["message"], refused);
    assert!(!server.program.log().contains(REFUSAL));
}

/// Both send phone notifications while some notifications are the Python server's: with one key,
/// which a new install makes once, and to the same registrations.
#[tokio::test]
async fn both_send_phone_notifications_with_one_key() {
    let push = FakePush::start();
    let account = ServiceAccount::new();
    let server = Server::start_with(&[push.settings(), account.settings()].concat());
    server.sql(include_str!("seeds/stock.sql")).await;
    server.sql("DELETE FROM user WHERE id = 90").await;
    let boss = server.session("admin").await;
    let viewer = server.session("viewer").await;
    done_request(&server).await;
    let pixel = WebPushPhone::new("pixel", &push);
    pixel.register(&server, "viewer").await;
    let config = server.get("/api/v1/push/config");
    let config = send(config.header("Cookie", cookie(&viewer))).await.json();
    let key = config["vapid_public_key"].as_str().unwrap();

    // Python's: the requester is told of a new photo.
    add_photo(&server, &boss, 1).await;
    let [first] = push.wait_for().await;
    assert_eq!(pixel.decrypt(&first)["kind"], "new_photo");
    pixel.vapid_claims(&first, key);

    let test = "/api/v1/push/devices/pixel/test";
    let test = send(server.write(Method::POST, test, &viewer)).await;
    assert_eq!(test.json()["ok"], true, "{}", test.text);
    let [_, second] = push.wait_for().await;
    assert_eq!(pixel.decrypt(&second)["kind"], "test");
    pixel.vapid_claims(&second, key);

    // An endpoint that one finds gone is gone for the other.
    push.reply(&[Reply::Status(410)]);
    add_photo(&server, &boss, 2).await;
    while server.count("SELECT count(*) FROM push_endpoint").await > 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let test = "/api/v1/push/devices/pixel/test";
    let test = send(server.write(Method::POST, test, &viewer)).await;
    assert_eq!(test.status, 409, "{}", test.text);
}
