//! What changes as time passes: sessions end and are renewed, wrong passwords are forgotten, and
//! last uses are saved. The routes run in this process, with a clock that the tests move.

mod support;

use axum::body::Body;
use axum::http::Request;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, HOST};
use serde_json::{Value, json};
use support::answer::Answer;
use support::callers::{PASSWORD, WRITES, cookie, hash, new_user, session_in};
use support::in_process::InProcess;
use time::Duration;

const ME: &str = "/api/v1/auth/me";
const TOKENS: &str = "/api/v1/tokens";
const MOMENT: Duration = Duration::microseconds(1);

async fn post(app: &InProcess, path: &str, session: &str, body: Value) -> Answer {
    let request = Request::post(path)
        .header(HOST, "localhost")
        .header(COOKIE, cookie(session))
        .header(CONTENT_TYPE, "application/json")
        .header(WRITES.0, WRITES.1);
    app.send(request.body(Body::from(body.to_string())).unwrap())
        .await
}

async fn sign_in(app: &InProcess, password: &str) -> Answer {
    let body = json!({"username": "alice", "password": password});
    post(app, "/api/v1/auth/login", "none", body).await
}

async fn me(app: &InProcess, session: &str) -> Answer {
    let request = Request::get(ME).header(COOKIE, cookie(session));
    app.send(request.body(Body::empty()).unwrap()).await
}

/// The routes, with a user named alice who has just signed in.
async fn with_alice(role: &str) -> (InProcess, String) {
    let app = InProcess::start().await;
    app.sql(&new_user("alice", role)).await;
    let answer = sign_in(&app, PASSWORD).await;
    assert_eq!(answer.status, 200, "{}", answer.text);
    (app, session_in(&answer))
}

// --- Sessions ----------------------------------------------------------------------------------

#[tokio::test]
async fn a_session_that_is_not_used_ends_after_30_days() {
    let (app, session) = with_alice("viewer").await;
    let end = app.value("SELECT expires_at FROM session").await;
    assert_eq!(end.as_deref(), Some("2026-12-01 09:00:00.000000"));

    app.clock.pass(Duration::days(30));
    let answer = me(&app, &session).await;

    assert_eq!(answer.status, 401);
    assert_eq!(answer.header("set-cookie"), None);
    let left = app.value("SELECT group_concat(id) FROM session").await;
    assert_eq!(left, None);
}

#[tokio::test]
async fn a_session_lasts_until_just_before_its_end() {
    let (app, session) = with_alice("viewer").await;

    app.clock.pass(Duration::days(30) - MOMENT);

    assert_eq!(me(&app, &session).await.status, 200);
}

/// It goes on for as long as it is used at least every 15 days.
#[tokio::test]
async fn a_session_in_use_is_renewed_when_half_its_time_is_gone() {
    let (app, session) = with_alice("viewer").await;

    app.clock.pass(Duration::days(15));
    assert_eq!(me(&app, &session).await.header("set-cookie"), None);
    app.clock.pass(MOMENT);
    let renewed = me(&app, &session).await;

    let cookie =
        format!("rc_session={session}; HttpOnly; Max-Age=2592000; Path=/; SameSite=strict; Secure");
    assert_eq!(renewed.header("set-cookie"), Some(cookie.as_str()));
    let end = app.value("SELECT expires_at FROM session").await;
    assert_eq!(end.as_deref(), Some("2026-12-16 09:00:00.000001"));
    assert_eq!(me(&app, &session).await.header("set-cookie"), None);
    app.clock.pass(Duration::days(29));
    assert_eq!(me(&app, &session).await.status, 200);
}

#[tokio::test]
async fn a_session_s_last_use_is_saved_every_5_minutes() {
    let (app, session) = with_alice("viewer").await;
    let last_seen = "SELECT last_seen_at FROM session";
    let start = Some("2026-11-01 09:00:00.000000".to_owned());

    app.clock.pass(Duration::minutes(5) - MOMENT);
    me(&app, &session).await;
    assert_eq!(app.value(last_seen).await, start);
    app.clock.pass(MOMENT);
    me(&app, &session).await;

    let later = Some("2026-11-01 09:05:00.000000".to_owned());
    assert_eq!(app.value(last_seen).await, later);
}

#[tokio::test]
async fn signing_out_ends_the_cookie_now() {
    let (app, session) = with_alice("viewer").await;

    let answer = post(&app, "/api/v1/auth/logout", &session, json!(null)).await;

    let cookie = "rc_session=\"\"; expires=Sun, 01 Nov 2026 09:00:00 GMT; HttpOnly; Max-Age=0; \
                  Path=/; SameSite=strict; Secure";
    assert_eq!(answer.header("set-cookie"), Some(cookie));
}

// --- Wrong passwords ---------------------------------------------------------------------------

#[tokio::test]
async fn a_blocked_username_can_sign_in_again_after_15_minutes() {
    let (app, _) = with_alice("viewer").await;
    for _ in 0..5 {
        assert_eq!(sign_in(&app, "wrong password!").await.status, 401);
        app.clock.pass(Duration::minutes(1));
    }

    assert_eq!(sign_in(&app, PASSWORD).await.status, 429);
    // The system's clock doesn't count.
    app.clock.set_ahead(Duration::days(1));
    assert_eq!(sign_in(&app, PASSWORD).await.status, 429);
    app.clock.pass(Duration::minutes(10) - MOMENT);
    assert_eq!(sign_in(&app, PASSWORD).await.status, 429);
    // The first of the five is now 15 minutes ago.
    app.clock.pass(MOMENT);
    assert_eq!(sign_in(&app, "wrong password!").await.status, 401);
    assert_eq!(sign_in(&app, PASSWORD).await.status, 429);
    app.clock.pass(Duration::minutes(1));
    assert_eq!(sign_in(&app, PASSWORD).await.status, 200);
}

// --- Machine tokens ----------------------------------------------------------------------------

#[tokio::test]
async fn a_token_s_times_are_shown_and_its_last_use_is_saved_every_minute() {
    let (app, session) = with_alice("admin").await;
    app.clock.pass(Duration::milliseconds(1500));
    let new = json!({"name": "HA", "role": "admin"});
    let made = post(&app, TOKENS, &session, new).await.json();
    let token = made["token"].as_str().unwrap();
    let listed = async || {
        let request = Request::get(TOKENS).header(AUTHORIZATION, format!("Bearer {token}"));
        let answer = app.send(request.body(Body::empty()).unwrap()).await;
        answer.json()[0]["last_used_at"].clone()
    };
    assert_eq!(made["created_at"], "2026-11-01T09:00:01.500000Z");
    let stored = format!(
        "SELECT created_at FROM machine_token WHERE token_hash = '{}'",
        hash(token)
    );
    let stored = app.value(&stored).await;
    assert_eq!(stored.as_deref(), Some("2026-11-01 09:00:01.500000"));

    app.clock.pass(Duration::milliseconds(500));
    assert_eq!(listed().await, "2026-11-01T09:00:02Z");
    app.clock.pass(Duration::minutes(1) - MOMENT);
    assert_eq!(listed().await, "2026-11-01T09:00:02Z");
    app.clock.pass(MOMENT);
    assert_eq!(listed().await, "2026-11-01T09:01:02Z");
}

#[tokio::test]
async fn what_happens_to_a_user_has_the_time_it_happened() {
    let (app, session) = with_alice("admin").await;
    app.sql("UPDATE user SET password_changed_at = '2026-01-01 00:00:00.000000'")
        .await;
    app.clock.pass(Duration::hours(1));
    let new = json!({"username": "bob", "password": PASSWORD, "role": "viewer"});

    let bob = post(&app, "/api/v1/users", &session, new).await.json();
    let passwords = json!({"current_password": PASSWORD, "new_password": "another password"});
    let changed = post(&app, "/api/v1/auth/password", &session, passwords).await;

    assert_eq!(bob["created_at"], "2026-11-01T10:00:00Z");
    assert_eq!(changed.status, 204);
    let times = "SELECT group_concat(password_changed_at, ' and ') FROM user";
    let now = "2026-11-01 10:00:00.000000";
    assert_eq!(app.value(times).await, Some(format!("{now} and {now}")));
}
