//! Signing in and out: `POST /api/v1/auth/login` and `/logout`, and the throttle on wrong
//! passwords.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::{Method, RequestBuilder};
use rstest::rstest;
use serde_json::json;
use support::answer::{Answer, send, send_together};
use support::callers::{PASSWORD, WRITES, cookie, hash, session_in, time_from_now};
use support::server::Server;

const LOGIN: &str = "/api/v1/auth/login";
const LOGOUT: &str = "/api/v1/auth/logout";
const FORWARDED: &str = "X-Forwarded-For";
const WRONG: &str = "wrong password!";

/// A sign-in as `name` with the right password, to which a test adds headers.
fn login(server: &Server, name: &str) -> RequestBuilder {
    login_with(server, name, PASSWORD)
}

fn login_with(server: &Server, name: &str, password: &str) -> RequestBuilder {
    let body = json!({"username": name, "password": password});
    let request = server.request(Method::POST, LOGIN).json(&body);
    request.header(WRITES.0, WRITES.1)
}

/// What is in the log after the start, which has the setup code.
fn log(server: &Server) -> String {
    server.program.log()
}

// --- Signing in --------------------------------------------------------------------------------

/// The password was hashed by release 1.4.0's code.
#[tokio::test]
async fn it_starts_a_session_and_returns_the_user() {
    let server = Server::start();
    server.user("alice", "editor").await;

    let answer = server.sign_in(" ALICE ", PASSWORD).await;

    assert_eq!(answer.status, 200);
    assert_json_snapshot!(answer.json());
    let session = session_in(&answer);
    // 32 random bytes in URL-safe base64.
    assert_eq!(session.len(), 43);
    let expected =
        format!("rc_session={session}; HttpOnly; Max-Age=2592000; Path=/; SameSite=strict; Secure");
    assert_eq!(answer.header("set-cookie"), Some(expected.as_str()));
    assert_eq!(server.me(&session).await.json(), answer.json());

    // Only a hash of it is stored.
    let stored = server.value("SELECT token_hash FROM session").await;
    assert_eq!(stored, Some(hash(&session)));
    assert!(!log(&server).contains(&session));
    assert!(!log(&server).contains(PASSWORD));
    let days = "SELECT CAST(round(julianday(expires_at) - julianday('now')) AS INTEGER)
                FROM session";
    assert_eq!(server.count(days).await, 30);
    // As Python stores them: times are compared as text.
    let forms = "SELECT count(*) FROM session JOIN user ON user.id = user_id
                 WHERE last_login_at = last_seen_at AND last_seen_at = session.created_at
                   AND last_login_at LIKE '____-__-__ __:__:__.______'
                   AND expires_at LIKE '____-__-__ __:__:__.______'";
    assert_eq!(server.count(forms).await, 1);
}

#[tokio::test]
async fn every_sign_in_starts_a_session_of_its_own() {
    let server = Server::start();
    let first = server.signed_in("alice", "viewer").await;

    let second = session_in(&server.sign_in("alice", PASSWORD).await);

    assert_ne!(first, second);
    assert_eq!(server.me(&first).await.status, 200);
    assert_eq!(server.me(&second).await.status, 200);
}

#[tokio::test]
async fn it_lasts_as_long_as_the_saved_setting_says() {
    let server = Server::start();
    server.user("alice", "viewer").await;
    server
        .sql(
            "INSERT INTO setting (key, value, secret, updated_at)
             VALUES ('session_days', '7', 0, '2026-11-01 08:00:00.000000')",
        )
        .await;

    let answer = server.sign_in("alice", PASSWORD).await;

    let cookie = answer.header("set-cookie").unwrap();
    assert!(cookie.contains("; Max-Age=604800;"), "{cookie}");
}

/// The answers are the same, so none tells which usernames exist.
#[tokio::test]
async fn a_wrong_password_and_an_unknown_or_disabled_user_look_the_same() {
    let server = Server::start();
    server.user("alice", "viewer").await;
    server.user("gone", "viewer").await;
    server.user("broken", "viewer").await;
    server
        .sql(
            "UPDATE user SET disabled_at = created_at WHERE username = 'gone';
             UPDATE user SET password_hash = 'not a hash' WHERE username = 'broken'",
        )
        .await;

    let wrong = server.sign_in("alice", WRONG).await;

    assert_snapshot!(wrong.summary());
    for (name, password) in [
        ("nobody", PASSWORD),
        ("gone", PASSWORD),
        ("broken", PASSWORD),
        ("alice", "Correct horse battery"),
        ("alice", "correct horse battery "),
    ] {
        let answer = server.sign_in(name, password).await;
        assert_eq!(answer.summary(), wrong.summary(), "{name}");
    }
    assert_eq!(server.count("SELECT count(*) FROM session").await, 0);
}

/// Argon2's settings are in the hash, so one made with others still verifies. Signing in stores
/// a new hash with today's.
#[rstest]
#[case::weaker(
    "$argon2id$v=19$m=8192,t=1,p=4$w+4TxtUEEG2yDTNJvKU+HA$EEvRqisR2SJ4Dz6cp0Ks+wLkQ/2GYFN1J97vSa+kpis"
)]
#[case::shorter("$argon2id$v=19$m=8192,t=2,p=1$m0KLUgqtCeM$QwWe5+yuETHpvj3+FuDfSA")]
#[tokio::test]
async fn a_password_hashed_with_older_settings_is_hashed_again(#[case] old: &str) {
    let server = Server::start();
    server.user("alice", "viewer").await;
    let stored = "SELECT password_hash FROM user";
    server
        .sql(&format!("UPDATE user SET password_hash = '{old}'"))
        .await;

    assert_eq!(server.sign_in("alice", WRONG).await.status, 401);
    assert_eq!(server.value(stored).await.as_deref(), Some(old));
    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 200);

    let new = server.value(stored).await.unwrap();
    assert!(new.starts_with("$argon2id$v=19$m=65536,t=3,p=4$"), "{new}");
    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 200);
    // Today's isn't replaced again.
    assert_eq!(server.value(stored).await.unwrap(), new);
}

#[tokio::test]
async fn it_works_from_the_internet_but_not_from_another_site() {
    let server = Server::start();
    server.user("alice", "viewer").await;

    let outside = login(&server, "alice").header(FORWARDED, "203.0.113.7");
    assert_eq!(send(outside).await.status, 200);

    let body = json!({"username": "alice", "password": PASSWORD});
    let bare = || server.request(Method::POST, LOGIN).json(&body);
    let refused = send(bare()).await;
    assert_snapshot!(refused.summary());
    // The app before the rename sent the old name (ADR-0026).
    let old = bare().header("X-Requested-With", "filament-tracker");
    assert_eq!(send(old).await.status, 200);
}

// --- HTTPS -------------------------------------------------------------------------------------

/// A browser drops a Secure cookie that comes over plain HTTP, except from its own computer. So
/// signing in is refused, before the password is looked at. The test's address, 127.0.0.1, is the
/// proxy where one is set. Each row has the Host header, the X-Forwarded-Proto headers with `&`
/// between them, and the status.
#[rstest]
#[case::not_set(&[], &[
    ("rollcall.lan:8000", "", 403),
    ("localhost:8000", "", 200),
    ("LOCALHOST", "", 200),
    ("127.0.0.1:8001", "", 200),
    ("[::1]:8001", "", 200),
    ("127.0.0.2", "", 403),
    ("localhost.example.com", "", 403),
    ("rollcall.lan@localhost", "", 403),
    ("localhost:port", "", 403),
    ("rollcall.lan", "https", 200),
    ("rollcall.lan", "http", 403),
    ("rollcall.lan", "HTTPS", 403),
    ("rollcall.lan", "http, https", 403),
    ("rollcall.lan", "http & https", 200),
    ("rollcall.lan", "https & http", 403),
])]
#[case::a_proxy(&[("FORWARDED_ALLOW_IPS", "127.0.0.1")], &[
    ("rollcall.lan", "", 403),
    ("rollcall.lan", "https", 200),
    ("rollcall.lan", "HTTPS", 200),
    ("rollcall.lan", "http, https", 200),
    ("rollcall.lan", "https, http", 403),
    ("rollcall.lan", "http", 403),
])]
#[case::another_proxy(&[("FORWARDED_ALLOW_IPS", "192.168.1.5")], &[
    ("rollcall.lan", "https", 403),
    ("localhost", "http", 200),
])]
#[case::cookies_that_are_not_secure(&[("COOKIE_SECURE", "false")], &[("rollcall.lan", "", 200)])]
#[tokio::test]
async fn it_needs_https(#[case] settings: &[(&str, &str)], #[case] requests: &[(&str, &str, u16)]) {
    let server = Server::start_with(settings);
    server.user("alice", "viewer").await;

    for (host, protocols, status) in requests {
        let mut request = login(&server, "alice").header("Host", *host);
        for protocol in protocols
            .split(" & ")
            .filter(|protocol| !protocol.is_empty())
        {
            request = request.header("X-Forwarded-Proto", protocol);
        }
        let answer = send(request).await;
        assert_eq!(answer.status, *status, "{host} {protocols:?}");
        if *status == 403 {
            // The sign-in form looks for this text.
            assert_eq!(answer.text, r#"{"detail":"sign-in needs https"}"#);
            assert_eq!(answer.header("set-cookie"), None);
        }
    }
}

/// uvicorn puts the client's address in place of the proxy's when it is sent, and RollCall's own
/// rule then finds no proxy.
#[tokio::test]
async fn a_forwarded_address_leaves_uvicorn_s_rule_for_https() {
    let server = Server::start_with(&[("FORWARDED_ALLOW_IPS", "127.0.0.1")]);
    server.user("alice", "viewer").await;

    for (protocol, status) in [("https", 200), ("HTTPS", 403)] {
        let request = login(&server, "alice").header("Host", "rollcall.lan");
        let request = request.header(FORWARDED, "192.168.1.20");
        let answer = send(request.header("X-Forwarded-Proto", protocol)).await;
        assert_eq!(answer.status, status, "{protocol}");
    }
}

#[tokio::test]
async fn a_refusal_for_https_does_not_count_as_a_wrong_password() {
    let server = Server::start();
    server.user("alice", "viewer").await;
    for _ in 0..25 {
        let request = login(&server, "alice").header("Host", "rollcall.lan");
        assert_eq!(send(request).await.status, 403);
    }

    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 200);
}

// --- The throttle ------------------------------------------------------------------------------

#[tokio::test]
async fn five_wrong_passwords_block_a_username() {
    let server = Server::start();
    server.user("alice", "viewer").await;
    for name in ["alice", "ALICE", " alice", "alice ", "Alice"] {
        assert_eq!(server.sign_in(name, WRONG).await.status, 401, "{name}");
    }

    let blocked = server.sign_in("alice", PASSWORD).await;

    assert_snapshot!(blocked.summary());
    assert_eq!(server.sign_in("someone-else", WRONG).await.status, 401);
}

/// The proxy's word for the client's address counts.
#[tokio::test]
async fn twenty_wrong_passwords_block_an_address() {
    let server = Server::start();
    server.user("alice", "viewer").await;
    let from = |name: &str, password: &str, address: &str| {
        send(login_with(&server, name, password).header(FORWARDED, address))
    };
    for number in 0..20 {
        let answer = from(&format!("user{number}"), WRONG, "203.0.113.7").await;
        assert_eq!(answer.status, 401);
    }

    assert_eq!(from("alice", PASSWORD, "203.0.113.7").await.status, 429);
    assert_eq!(from("alice", PASSWORD, "203.0.113.8").await.status, 200);
}

#[tokio::test]
async fn signing_in_clears_the_username_s_count() {
    let server = Server::start();
    server.user("alice", "viewer").await;

    for _ in 0..2 {
        for _ in 0..4 {
            assert_eq!(server.sign_in("alice", WRONG).await.status, 401);
        }
        assert_eq!(server.sign_in("alice", PASSWORD).await.status, 200);
    }
}

/// Each guess counts from when it is made, not from when it turns out to be wrong. So guesses that
/// wait for each other can't all be tried.
#[tokio::test]
async fn guesses_at_the_same_moment_are_limited_too() {
    let server = Server::start();
    server.user("alice", "viewer").await;

    let for_a_name = (0..60).map(|_| login_with(&server, "alice", WRONG));
    let for_a_name = send_together(for_a_name).await;

    assert_eq!(for_a_name, [[401].repeat(5), [429].repeat(55)].concat());
    // Those refused didn't count, so 15 more are tried from this address.
    let from_an_address = (0..60).map(|n| login_with(&server, &format!("user{n}"), WRONG));
    let from_an_address = send_together(from_an_address).await;
    assert_eq!(
        from_an_address,
        [[401].repeat(15), [429].repeat(45)].concat()
    );
}

#[tokio::test]
async fn a_right_password_among_others_does_not_block_its_user() {
    let server = Server::start();
    server.user("alice", "viewer").await;

    let wrong = (0..4).map(|_| login_with(&server, "alice", WRONG));
    let together = send_together(wrong.chain([login(&server, "alice")])).await;

    assert_eq!(together, [200, 401, 401, 401, 401]);
    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 200);

    // More right ones than may be wrong.
    let right = send_together((0..12).map(|_| login(&server, "alice"))).await;
    assert_eq!(right, [200; 12]);
    // Only the four wrong ones count for the address.
    for number in 0..16 {
        let answer = server.sign_in(&format!("user{number}"), WRONG).await;
        assert_eq!(answer.status, 401, "{number}");
    }
    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 429);
}

// --- Signing out -------------------------------------------------------------------------------

async fn sign_out(server: &Server, session: &str) -> Answer {
    send(server.write(Method::POST, LOGOUT, session)).await
}

/// The answer without the time in its cookie, which is now.
fn without_time(answer: &Answer) -> String {
    let summary = answer.summary();
    let (before, rest) = summary.split_once("expires=").unwrap();
    let (time, after) = rest.split_once(" GMT;").unwrap();
    // Such as `Wed, 30 Dec 2026 21:42:02`.
    assert_eq!(time.len(), 25, "{time}");
    format!("{before}expires=<now> GMT;{after}")
}

#[tokio::test]
async fn signing_out_ends_this_session_only() {
    let server = Server::start();
    let here = server.signed_in("alice", "viewer").await;
    let elsewhere = session_in(&server.sign_in("alice", PASSWORD).await);

    let answer = sign_out(&server, &here).await;

    assert_snapshot!(without_time(&answer));
    assert_eq!(server.me(&here).await.status, 401);
    assert_eq!(server.me(&elsewhere).await.status, 200);
    // Again, or without a session at all, succeeds too.
    let again = sign_out(&server, &here).await;
    assert_eq!(without_time(&again), without_time(&answer));
    let none = server.request(Method::POST, LOGOUT);
    let none = send(none.header(WRITES.0, WRITES.1)).await;
    assert_eq!(without_time(&none), without_time(&answer));
}

#[tokio::test]
async fn signing_out_needs_the_write_header() {
    let server = Server::start();
    let session = server.session("viewer").await;
    let request = server.request(Method::POST, LOGOUT);

    let answer = send(request.header("Cookie", cookie(&session))).await;

    assert_eq!(answer.status, 403);
    assert_eq!(
        answer.text,
        r#"{"detail":"missing x-requested-with header"}"#
    );
    assert_eq!(server.me(&session).await.status, 200);
}

/// Neither signing out nor signing in renews the session the request came with.
#[tokio::test]
async fn signing_out_is_not_undone_by_a_renewal() {
    let server = Server::start_with(&[("COOKIE_SECURE", "false")]);
    let session = server.session("viewer").await;
    let end = time_from_now("+1 days");
    server
        .sql(&format!("UPDATE session SET expires_at = {end}"))
        .await;

    let answer = sign_out(&server, &session).await;

    // One Set-Cookie header, which `header` checks.
    let cookie = answer.header("set-cookie").unwrap();
    assert!(cookie.starts_with(r#"rc_session=""; expires="#), "{cookie}");
    assert!(cookie.ends_with("; HttpOnly; Max-Age=0; Path=/; SameSite=strict"));
    assert_eq!(server.count("SELECT count(*) FROM session").await, 0);
}
