//! Phone notifications, checked at the push service that receives them: the test notification,
//! through Web Push and through FCM.

mod support;

use std::time::{SystemTime, UNIX_EPOCH};

use insta::assert_snapshot;
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::fake_push::{self, FakePush, Reply};
use support::phones::{FcmPhone, WebPushPhone};
use support::server::Server;
use support::service_account::{EMAIL, PROJECT, ServiceAccount};

const WEEK: i64 = 7 * 24 * 3600;

async fn send_test(server: &Server, session: &str, phone: &str) -> Answer {
    let request = server
        .request(Method::POST, &format!("/api/v1/push/devices/{phone}/test"))
        .header("Cookie", cookie(session))
        .header("X-Requested-With", "rollcall");
    send(request).await
}

async fn vapid_public_key(server: &Server, session: &str) -> String {
    let request = server.get("/api/v1/push/config");
    let answer = send(request.header("Cookie", cookie(session))).await;
    answer.json()["vapid_public_key"].as_str().unwrap().into()
}

fn payload() -> Value {
    json!({
        "kind": "test",
        "title": "Test notification",
        "text": "Phone notifications work on this phone.",
        "path": "/",
    })
}

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    now.as_secs().cast_signed()
}

/// Nothing that would let someone else send to a phone, or read what was sent, is logged.
fn assert_not_logged(server: &Server, secrets: &[&str]) {
    let log = server.program.log();
    for secret in secrets {
        assert!(!log.contains(secret), "{secret} is in the log: {log}");
    }
}

#[tokio::test]
async fn a_web_push_is_encrypted_for_the_phone_and_signed_by_the_server() {
    let push = FakePush::start();
    let server = Server::start_with(&push.settings());
    let viewer = server.session("viewer").await;
    let phone = WebPushPhone::new("pixel", &push);
    phone.register(&server, "viewer").await;

    let answer = send_test(&server, &viewer, &phone.id).await;

    assert_eq!(answer.status, 200);
    assert_eq!(
        answer.json(),
        json!({"ok": true, "message": "Sent a test notification to this phone."})
    );
    let [message] = push.wait_for().await;
    assert_eq!(phone.decrypt(&message), payload());
    // The fields in the order that Python sent them.
    assert_snapshot!(phone.decrypt(&message).to_string());
    let public_key = vapid_public_key(&server, &viewer).await;
    let claims = phone.vapid_claims(&message, &public_key);
    assert_eq!(claims["sub"], "mailto:rollcall@localhost");
    let left = claims["exp"].as_i64().unwrap() - now();
    assert!(left > 0 && left <= 24 * 3600, "{left}");
    assert_eq!(message.header("TTL"), WEEK.to_string());
    assert_eq!(message.header("Urgency"), "normal");
    assert_eq!(message.header("Content-Type"), "application/octet-stream");

    let (_, auth) = phone.keys();
    assert_not_logged(
        &server,
        &[&phone.endpoint(), &auth, "Phone notifications work"],
    );
}

#[rstest]
#[tokio::test]
async fn a_gone_endpoint_is_dropped(#[values(404, 410)] status: u16) {
    let push = FakePush::start();
    push.reply(&[Reply::Status(status)]);
    let server = Server::start_with(&push.settings());
    let viewer = server.session("viewer").await;
    let phone = WebPushPhone::new("pixel", &push);
    phone.register(&server, "viewer").await;

    let answer = send_test(&server, &viewer, &phone.id).await;

    let message = "This phone's push endpoint is gone.";
    assert_eq!(answer.json(), json!({"ok": false, "message": message}));
    let endpoints = server.value("SELECT count(*) FROM push_endpoint").await;
    assert_eq!(endpoints.as_deref(), Some("0"));
    // Nothing more is sent to it.
    let again = send_test(&server, &viewer, &phone.id).await;
    assert_eq!(again.status, 409);
    assert_eq!(push.attempts(), 1);
}

/// The last case takes 15 seconds: that is how long the server waits for a push service.
#[rstest]
#[case(Reply::Status(503), "The push service answered 503.")]
#[case(Reply::Status(400), "The push service answered 400.")]
#[case(Reply::Silence, "The push service didn't answer in time.")]
#[tokio::test]
async fn a_push_service_that_fails_is_named_and_the_endpoint_kept(
    #[case] reply: Reply,
    #[case] message: &str,
) {
    let push = FakePush::start();
    push.reply(&[reply]);
    let server = Server::start_with(&push.settings());
    let viewer = server.session("viewer").await;
    let phone = WebPushPhone::new("pixel", &push);
    phone.register(&server, "viewer").await;

    let answer = send_test(&server, &viewer, &phone.id).await;

    assert_eq!(answer.status, 200);
    assert_eq!(answer.json(), json!({"ok": false, "message": message}));
    // It waits for the one result: no retries.
    assert_eq!(push.attempts(), 1);
    assert!(push.messages().is_empty());
    let endpoints = server.value("SELECT count(*) FROM push_endpoint").await;
    assert_eq!(endpoints.as_deref(), Some("1"));
    assert_not_logged(&server, &[fake_push::REFUSAL, &phone.endpoint()]);
}

#[tokio::test]
async fn an_fcm_message_is_sent_with_a_token_that_the_service_account_signed_for() {
    let push = FakePush::start();
    let account = ServiceAccount::new();
    let server = Server::start_with(&[push.settings(), account.settings()].concat());
    let viewer = server.session("viewer").await;
    let phone = FcmPhone::new("pixel");
    phone.register(&server, "viewer").await;

    let answer = send_test(&server, &viewer, &phone.id).await;

    assert_eq!(
        answer.json(),
        json!({"ok": true, "message": "Sent a test notification to this phone."})
    );
    let [message] = push.wait_for().await;
    assert_eq!(
        message.path,
        format!("/v1/projects/{PROJECT}/messages:send")
    );
    assert_eq!(
        message.header("Authorization"),
        "Bearer fake-access-token-1"
    );
    assert_eq!(message.header("Content-Type"), "application/json");
    let body: Value = serde_json::from_slice(&message.body).unwrap();
    let android = json!({"priority": "high", "ttl": format!("{WEEK}s")});
    assert_eq!(
        body,
        json!({"message": {"token": phone.token, "data": payload(), "android": android}})
    );

    assert_snapshot!(str::from_utf8(&message.body).unwrap());

    let assertions = push.assertions();
    assert_eq!(assertions.len(), 1);
    let claims = account.claims(&assertions[0]);
    assert_eq!(claims["iss"], EMAIL);
    let scope = "https://www.googleapis.com/auth/firebase.messaging";
    assert_eq!(claims["scope"], scope);
    // What is signed is for Google, wherever a test has it sent.
    assert_eq!(claims["aud"], "https://oauth2.googleapis.com/token");
    let issued = claims["iat"].as_i64().unwrap();
    assert!(issued <= now() && now() < issued + 3600);
    assert_eq!(claims["exp"], issued + 3600);

    let key_line = account.private_key.lines().nth(1).unwrap();
    assert_not_logged(
        &server,
        &[key_line, &assertions[0], "fake-access-token", &phone.token],
    );
}

#[rstest]
#[case(400, "Google refused the Firebase service-account key.")]
#[case(500, "Google's sign-in for Firebase couldn't be reached.")]
#[tokio::test]
async fn no_access_token_means_no_fcm_message(#[case] status: u16, #[case] message: &str) {
    let push = FakePush::start();
    push.refuse_tokens(status);
    let account = ServiceAccount::new();
    let server = Server::start_with(&[push.settings(), account.settings()].concat());
    let viewer = server.session("viewer").await;
    let phone = FcmPhone::new("pixel");
    phone.register(&server, "viewer").await;

    let answer = send_test(&server, &viewer, &phone.id).await;

    assert_eq!(answer.json(), json!({"ok": false, "message": message}));
    assert_eq!(push.token_requests(), 1);
    assert_eq!(push.attempts(), 0);
    assert_not_logged(&server, &[fake_push::REFUSAL]);
}
