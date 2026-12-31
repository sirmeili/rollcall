//! Phones that register for phone notifications: what the server gives them to do it with, what
//! they give the server, and how long a registration lasts. Sending is in phone_notifications.rs.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::{cookie, hash, time_from_now};
use support::fake_push::FakePush;
use support::jwt::{base64, unbase64};
use support::phones::{FcmPhone, WebPushPhone};
use support::program::ADMIN_TOKEN;
use support::server::Server;
use support::service_account::ServiceAccount;

const CONFIG: &str = "/api/v1/push/config";
const OUTSIDE: (&str, &str) = ("X-Forwarded-For", "203.0.113.7");
const ROW: &str = "SELECT route || ' ' || endpoint || ' ' || coalesce(p256dh, '-') || ' ' ||
                          coalesce(auth, '-') || ' ' || failures FROM push_endpoint";

fn path(id: &str) -> String {
    format!("/api/v1/push/devices/{id}")
}

/// A user's phone, which has registered nothing.
async fn add_phone(server: &Server, id: &str, username: &str) {
    server
        .sql(&format!(
            "INSERT INTO device (id, name, token_hash, created_at, user_id)
             VALUES ('{id}', 'Pixel 9', '{hash}', {now},
                     (SELECT id FROM user WHERE username = '{username}'))",
            hash = hash(&format!("rcd_{id}")),
            now = time_from_now("+0 days"),
        ))
        .await;
}

/// A server with a Viewer and their phone `pixel`. Returns the Viewer's session too.
async fn with_phone() -> (Server, String) {
    let server = Server::start();
    let session = server.session("viewer").await;
    add_phone(&server, "pixel", "viewer").await;
    (server, session)
}

async fn register(server: &Server, session: &str, id: &str, body: &Value) -> Answer {
    send(server.write(Method::PUT, &path(id), session).json(body)).await
}

async fn remove(server: &Server, session: &str, id: &str) -> Answer {
    send(server.write(Method::DELETE, &path(id), session)).await
}

async fn send_test(server: &Server, session: &str, id: &str) -> Answer {
    let path = format!("{}/test", path(id));
    send(server.write(Method::POST, &path, session)).await
}

async fn config(server: &Server, session: &str) -> Answer {
    let request = server.get(CONFIG).header("Cookie", cookie(session));
    let answer = send(request).await;
    assert_eq!(answer.status, 200, "{}", answer.text);
    answer
}

/// What a phone sends, with a public key that is a point of the curve.
fn web_push() -> Value {
    let (p256dh, auth) = WebPushPhone::new("pixel", &FakePush::start()).keys();
    json!({
        "route": "web_push",
        "endpoint": "https://push.example.com/up/abc",
        "p256dh": p256dh,
        "auth": auth,
    })
}

/// The same with some fields changed, or left out if they are null.
fn with(changes: &Value) -> Value {
    let mut body = web_push();
    for (name, value) in changes.as_object().unwrap() {
        body[name] = value.clone();
    }
    body
}

fn told(asked: impl std::fmt::Display, answer: &Answer) -> String {
    let asked = asked.to_string();
    let asked = if asked.len() > 200 { "(long)" } else { &asked };
    format!("{asked}\n{} {}\n\n", answer.status, answer.text)
}

// --- What a phone registers with ---------------------------------------------------------------

#[tokio::test]
async fn a_user_gets_the_server_s_public_key() {
    let server = Server::start();
    let session = server.session("viewer").await;

    let answer = config(&server, &session).await;

    let key = answer.json()["vapid_public_key"]
        .as_str()
        .unwrap()
        .to_owned();
    // A point of the curve, uncompressed.
    let bytes = unbase64(&key);
    assert_eq!((bytes.len(), bytes[0]), (65, 4));
    assert_snapshot!(answer.summary().replace(&key, "<key>"));
    // From outside too.
    let request = server.get(CONFIG).header(OUTSIDE.0, OUTSIDE.1);
    let outside = send(request.header("Cookie", cookie(&session))).await;
    assert_eq!(outside.text, answer.text);
    // It is stored sealed, with its public half beside it.
    let stored = server.value("SELECT private_key FROM vapid_key").await;
    assert!(stored.unwrap().starts_with("v1:"));
    let public = server.value("SELECT public_key FROM vapid_key").await;
    assert_eq!(public, Some(key));
}

#[tokio::test]
async fn with_firebase_a_phone_also_gets_its_client_settings() {
    let account = ServiceAccount::new();
    let settings = account.settings();
    let server = Server::start_with(&settings);
    let session = server.session("viewer").await;

    let answer = config(&server, &session).await;

    // Not in a snapshot, where the key would look like a real one.
    let given = |name| settings.iter().find(|(known, _)| *known == name).unwrap().1;
    let expected = json!({
        "project_id": given("FIREBASE_PROJECT_ID"),
        "app_id": given("FIREBASE_APP_ID"),
        "api_key": given("FIREBASE_API_KEY"),
        "sender_id": given("FIREBASE_SENDER_ID"),
    });
    assert_eq!(answer.json()["firebase"], expected);
    assert!(!answer.text.contains("PRIVATE KEY"));
}

/// Without one of the five settings, or with a key that isn't one, Firebase is off.
#[tokio::test]
async fn firebase_needs_all_five_settings_and_a_real_key() {
    let account = ServiceAccount::new();
    let all = account.settings();
    for missing in 0..=all.len() {
        let mut settings = all.clone();
        if missing < all.len() {
            settings.remove(missing);
        } else {
            settings[4].1 =
                r#"{"type": "service_account", "client_email": "a", "private_key": "b"}"#;
        }
        let server = Server::start_with(&settings);
        let session = server.session("viewer").await;

        let firebase = config(&server, &session).await.json()["firebase"].take();
        assert_eq!(firebase, Value::Null, "{missing}");
        // So a phone that has an FCM token gets nothing.
        FcmPhone::new("pixel").register(&server, "viewer").await;
        let answer = send_test(&server, &session, "pixel").await;
        let message = "Firebase isn't set up on this server.";
        assert_eq!(answer.json(), json!({"ok": false, "message": message}));
    }
}

/// Every route: a token stands for no one, and another site can't write.
#[tokio::test]
async fn only_a_signed_in_user_registers_a_phone() {
    let (server, session) = with_phone().await;

    let mut said = String::new();
    let test = format!("{}/test", path("pixel"));
    for (method, path) in [
        (Method::GET, CONFIG),
        (Method::PUT, &path("pixel")),
        (Method::DELETE, &path("pixel")),
        (Method::POST, &test),
    ] {
        let request = || server.request(method.clone(), path);
        for (who, request) in [
            ("nobody", request()),
            ("the phone itself", request().bearer_auth("rcd_pixel")),
            ("the admin token", request().bearer_auth(ADMIN_TOKEN)),
            (
                "the phone itself outside",
                request()
                    .bearer_auth("rcd_pixel")
                    .header(OUTSIDE.0, OUTSIDE.1),
            ),
        ] {
            said += &told(format!("{method} {path} {who}"), &send(request).await);
        }
        if method != Method::GET {
            let bare = request().header("Cookie", cookie(&session));
            said += &told(format!("{method} {path} no header"), &send(bare).await);
        }
    }
    assert_snapshot!(said);
}

// --- Registering -------------------------------------------------------------------------------

/// From anywhere: a phone's push service can give it a new endpoint at any time.
#[tokio::test]
async fn a_phone_registers_and_is_removed() {
    let (server, session) = with_phone().await;
    let body = web_push();
    let outside = |method: Method| {
        let request = server.write(method, &path("pixel"), &session);
        request.header(OUTSIDE.0, OUTSIDE.1)
    };

    let answer = send(outside(Method::PUT).json(&body)).await;

    assert_eq!(answer.status, 200, "{}", answer.text);
    assert_snapshot!(answer.json_without(&["registered_at"]).to_string());
    let text = |name: &str| body[name].as_str().unwrap().to_owned();
    let (endpoint, key, auth) = (text("endpoint"), text("p256dh"), text("auth"));
    let row = format!("web_push {endpoint} {key} {auth} 0");
    assert_eq!(server.value(ROW).await, Some(row));

    let removed = send(outside(Method::DELETE)).await;
    assert_eq!((removed.status, removed.text.as_str()), (204, ""));
    let left = "SELECT count(*) FROM push_endpoint";
    assert_eq!(server.count(left).await, 0);
    // Removing it again is fine.
    assert_eq!(remove(&server, &session, "pixel").await.status, 204);
    let answer = send_test(&server, &session, "pixel").await;
    assert_snapshot!(told("a test", &answer));

    let log = server.program.log();
    for secret in [endpoint, key, auth] {
        assert!(!log.contains(&secret), "{log}");
    }
}

#[tokio::test]
async fn a_phone_of_the_google_flavor_registers_its_token() {
    let (server, session) = with_phone().await;
    let token = "fcm-token_1:ABC";

    let body = json!({"route": "fcm", "endpoint": token});
    let answer = register(&server, &session, "pixel", &body).await;

    assert_eq!(answer.json()["route"], "fcm", "{}", answer.text);
    let row = format!("fcm {token} - - 0");
    assert_eq!(server.value(ROW).await, Some(row));
    // One that changes its route leaves nothing of the old one.
    register(&server, &session, "pixel", &web_push()).await;
    register(&server, &session, "pixel", &body).await;
    let row = format!("fcm {token} - - 0");
    assert_eq!(server.value(ROW).await, Some(row));
}

/// The app sends its endpoint each time it starts. That must not hide that sending to it fails.
#[tokio::test]
async fn the_same_endpoint_again_keeps_its_history() {
    let (server, session) = with_phone().await;
    let mut body = web_push();
    let first = register(&server, &session, "pixel", &body).await;
    assert_eq!(first.status, 200, "{}", first.text);
    let history = "UPDATE push_endpoint SET registered_at = '2026-10-01 08:00:00.000000',
                       last_success_at = '2026-10-02 08:00:00.000000', failures = 2,
                       failing_since = '2026-10-03 08:00:00.000000'";
    let about = "SELECT registered_at || ' ' || coalesce(last_success_at, '-') || ' ' || failures
                        || ' ' || coalesce(failing_since, '-') FROM push_endpoint";
    server.sql(history).await;
    let before = server.value(about).await;

    let same = register(&server, &session, "pixel", &body).await;

    assert_eq!(same.json()["registered_at"], "2026-10-01T08:00:00Z");
    assert_eq!(server.value(about).await, before);

    for (name, value) in [
        ("auth", base64(&[7; 16])),
        ("endpoint", "https://push.example.com/up/new".to_owned()),
    ] {
        server.sql(history).await;
        body[name] = json!(value);
        let changed = register(&server, &session, "pixel", &body).await;
        assert!(
            changed.json()["registered_at"].as_str() > Some("2026-12"),
            "{name}"
        );
        let after = server.value(about).await.unwrap();
        assert!(after.ends_with(" - 0 -"), "{name}: {after}");
    }
}

#[tokio::test]
async fn what_is_wrong_with_a_registration_is_told() {
    let (server, session) = with_phone().await;
    let mut said = String::new();
    let long = format!("https://push.example.com/{}", "a".repeat(2024));
    for changes in [
        json!({"endpoint": "http://push.example.com/up/abc"}),
        json!({"endpoint": "https://"}),
        json!({"endpoint": "HTTPS://push.example.com"}),
        json!({"endpoint": long}),
        json!({"endpoint": 1, "p256dh": null, "auth": []}),
        json!({"p256dh": "not base64!", "auth": "é"}),
        json!({"p256dh": "AAAA", "auth": "AAAA"}),
        json!({"p256dh": "A".repeat(87), "auth": "A".repeat(65)}),
        json!({"p256dh": "A".repeat(129), "auth": "A"}),
        json!({"p256dh": "", "auth": ""}),
        json!({"extra": "field"}),
        json!({"route": "carrier_pigeon"}),
        json!({"route": "fcm"}),
        json!({"route": null}),
        json!({"route": 1}),
        json!({"route": "WEB_PUSH", "extra": 1}),
    ] {
        let answer = register(&server, &session, "pixel", &with(&changes)).await;
        said += &told(&changes, &answer);
    }
    for body in [
        json!({}),
        json!([]),
        json!("web_push"),
        json!({"endpoint": "a"}),
        json!({"route": "web_push"}),
        json!({"route": "fcm"}),
        json!({"route": "fcm", "endpoint": ""}),
        json!({"route": "fcm", "endpoint": "a b"}),
        json!({"route": "fcm", "endpoint": "a\n"}),
        json!({"route": "fcm", "endpoint": "a".repeat(4097)}),
        json!({"route": "fcm", "endpoint": 1, "auth": "x"}),
    ] {
        said += &told(&body, &register(&server, &session, "pixel", &body).await);
    }
    let nothing = server.write(Method::PUT, &path("pixel"), &session);
    said += &told("nothing", &send(nothing).await);
    assert_snapshot!(said);
    assert_eq!(server.count("SELECT count(*) FROM push_endpoint").await, 0);
}

/// Every way in which base64 can be written that the server has always taken.
#[tokio::test]
async fn keys_and_endpoints_that_are_unusual_are_taken() {
    let (server, session) = with_phone().await;
    let auth = base64(&[251; 16]);
    let other_alphabet = auth.replace('-', "+").replace('_', "/");
    let mut said = String::new();
    for changes in [
        json!({"auth": auth}),
        json!({"auth": format!("{auth}==")}),
        json!({"auth": format!("{auth}=")}),
        json!({"auth": other_alphabet}),
        json!({"auth": format!("{} \n{}!", &auth[..5], &auth[5..])}),
        json!({"auth": format!("{}B", &auth[..21])}),
        json!({"auth": format!("{auth}==AAAA")}),
        json!({"auth": format!("{auth}AAAA")}),
        json!({"endpoint": format!("https://{}", "é".repeat(2040))}),
        json!({"endpoint": "https:// "}),
    ] {
        let answer = register(&server, &session, "pixel", &with(&changes)).await;
        let answer = if answer.status == 200 {
            "taken".to_owned()
        } else {
            answer.text
        };
        let name = if changes.to_string().len() > 200 {
            "(long)".to_owned()
        } else {
            changes.to_string()
        };
        said += &format!("{name}: {answer}\n");
    }
    let longest = json!({"route": "fcm", "endpoint": "a".repeat(4096)});
    let longest = register(&server, &session, "pixel", &longest).await;
    assert_eq!(longest.status, 200);
    assert_snapshot!(said);
}

/// Someone else's phone, a shared one and a revoked one are all "no such phone".
#[tokio::test]
async fn only_the_user_s_own_phone_is_registered() {
    let (server, _) = with_phone().await;
    let mallory = server.session("admin").await;
    server.store_device_token("shared").await;
    add_phone(&server, "revoked", "admin").await;
    server
        .sql("UPDATE device SET revoked_at = created_at WHERE id = 'revoked'")
        .await;

    for id in ["pixel", "shared", "revoked", "nobody"] {
        for answer in [
            register(&server, &mallory, id, &web_push()).await,
            remove(&server, &mallory, id).await,
            send_test(&server, &mallory, id).await,
        ] {
            let refused = r#"{"detail":"no such phone of yours"}"#;
            assert_eq!(
                (answer.status, answer.text.as_str()),
                (404, refused),
                "{id}"
            );
        }
    }
    let left = "SELECT count(*) FROM push_endpoint";
    assert_eq!(server.count(left).await, 0);
}

// --- The test notification ---------------------------------------------------------------------

#[tokio::test]
async fn each_phone_gets_a_test_every_30_seconds() {
    let push = FakePush::start();
    let server = Server::start();
    let session = server.session("viewer").await;
    for id in ["pixel", "tablet"] {
        WebPushPhone::new(id, &push)
            .register(&server, "viewer")
            .await;
    }

    assert_eq!(send_test(&server, &session, "pixel").await.status, 200);
    let too_soon = send_test(&server, &session, "pixel").await;

    assert_snapshot!(told("again", &too_soon));
    assert_eq!(send_test(&server, &session, "tablet").await.status, 200);
    assert_eq!(push.attempts(), 2);
}

/// A phone that isn't registered doesn't start the wait.
#[tokio::test]
async fn a_refused_test_does_not_count() {
    let push = FakePush::start();
    let server = Server::start();
    let session = server.session("viewer").await;
    add_phone(&server, "pixel", "viewer").await;
    assert_eq!(send_test(&server, &session, "pixel").await.status, 409);

    server.sql("DELETE FROM device WHERE id = 'pixel'").await;
    WebPushPhone::new("pixel", &push)
        .register(&server, "viewer")
        .await;

    assert_eq!(send_test(&server, &session, "pixel").await.status, 200);
}

/// A success is saved, a failed test isn't counted: nothing that the user missed was given up.
#[rstest]
#[tokio::test]
async fn a_test_that_works_ends_the_failures(#[values(true, false)] works: bool) {
    let push = FakePush::start();
    if !works {
        push.reply(&[support::fake_push::Reply::Status(500)]);
    }
    let server = Server::start();
    let session = server.session("viewer").await;
    WebPushPhone::new("pixel", &push)
        .register(&server, "viewer")
        .await;
    server
        .sql("UPDATE push_endpoint SET failures = 2, failing_since = registered_at")
        .await;

    send_test(&server, &session, "pixel").await;

    let about = "SELECT failures || ' ' || (failing_since IS NULL) || ' ' ||
                        (last_success_at IS NULL) FROM push_endpoint";
    let expected = if works { "0 1 0" } else { "2 0 1" };
    assert_eq!(server.value(about).await.as_deref(), Some(expected));
}

// --- The server's key --------------------------------------------------------------------------

/// The key is made once: a phone that registered with it is not reached with another.
#[tokio::test]
async fn the_key_stays_when_the_server_starts_again() {
    let server = Server::start();
    let session = server.session("viewer").await;
    let before = config(&server, &session).await.text;

    let server = server.start_again(&[]);

    assert_eq!(config(&server, &session).await.text, before);
}

/// A database that was restored without its settings key can't open the key. Phones that
/// registered with the old one would never get anything, so they are forgotten.
#[tokio::test]
async fn a_key_that_can_t_be_opened_is_made_again() {
    let key = |byte: u8| ("SETTINGS_KEY", base64_with_padding(byte));
    let (name, first) = key(1);
    let server = Server::start_with(&[(name, &first)]);
    let session = server.session("viewer").await;
    let before = config(&server, &session).await.json()["vapid_public_key"].take();
    let push = FakePush::start();
    WebPushPhone::new("pixel", &push)
        .register(&server, "viewer")
        .await;
    FcmPhone::new("tablet").register(&server, "viewer").await;
    let made = "SELECT created_at FROM vapid_key";
    server
        .sql("UPDATE vapid_key SET created_at = '2026-10-01 08:00:00.000000'")
        .await;

    let (name, second) = key(2);
    let server = server.start_again(&[(name, &second)]);

    let after = config(&server, &session).await.json()["vapid_public_key"].take();
    assert_ne!(after, before);
    let left = "SELECT group_concat(device_id) FROM push_endpoint";
    assert_eq!(server.value(left).await.as_deref(), Some("tablet"));
    assert_eq!(server.count("SELECT count(*) FROM vapid_key").await, 1);
    assert_snapshot!(server.value(made).await.unwrap());
    let warning = "the VAPID key can't be opened with this settings key, so a new one was made; \
                   every phone registers for phone notifications again";
    server.program.wait_for_log(warning, 1);
    // What is sent now is signed with the new one.
    let tablet = WebPushPhone::new("laptop", &push);
    tablet.register(&server, "viewer").await;
    send_test(&server, &session, "laptop").await;
    let [message] = push.wait_for().await;
    tablet.vapid_claims(&message, after.as_str().unwrap());
}

/// 32 bytes in base64, which has one `=` at the end.
fn base64_with_padding(byte: u8) -> String {
    format!("{}=", base64(&[byte; 32]))
}
