//! A signed-in user's own account, `/api/v1/auth/me`: what it shows, changing the email address
//! and the notification settings, and changing the password.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send, send_together};
use support::callers::{PASSWORD, cookie, hash, session_in};
use support::server::Server;

const ME: &str = "/api/v1/auth/me";
const CHANGE_PASSWORD: &str = "/api/v1/auth/password";
const NEW_PASSWORD: &str = "a brand new passphrase";

async fn change(server: &Server, session: &str, body: &Value) -> Answer {
    send(server.write(Method::PATCH, ME, session).json(body)).await
}

async fn change_password(server: &Server, session: &str, current: &str, new: &str) -> Answer {
    let body = json!({"current_password": current, "new_password": new});
    let request = server.write(Method::POST, CHANGE_PASSWORD, session);
    send(request.json(&body)).await
}

/// The notification settings as `kind channel on`, with a `*` on those the user chose.
fn settings(answer: &Answer) -> Vec<String> {
    let me = answer.json();
    let settings = me["notifications"].as_array().unwrap().iter();
    settings
        .map(|setting| {
            let text = |name: &str| setting[name].as_str().unwrap().to_owned();
            let on = if setting["on"] == true { "on" } else { "off" };
            let chosen = if setting["default"] == true { "" } else { "*" };
            format!("{} {} {on}{chosen}", text("kind"), text("channel"))
        })
        .collect()
}

// --- What it shows -----------------------------------------------------------------------------

/// The kinds of notification a role may choose, and what each is until the user chooses.
#[rstest]
#[case::a_viewer("viewer", false)]
#[case::a_requester("viewer", true)]
#[case::an_editor("editor", false)]
#[case::an_admin_who_is_a_requester("admin", true)]
#[tokio::test]
async fn it_shows_the_user_and_what_their_role_may_be_told(
    #[case] role: &str,
    #[case] requester: bool,
) {
    let server = Server::start();
    let session = server.session(role).await;
    server
        .sql(&format!("UPDATE user SET requester = {requester}"))
        .await;

    let answer = server.me(&session).await;

    assert_eq!(answer.status, 200);
    let name = if requester { "requester" } else { "user" };
    assert_json_snapshot!(format!("a_{role}_{name}"), answer.json());
}

/// Someone who made a request keeps hearing about it, also once they are no longer a Requester.
#[tokio::test]
async fn it_shows_whether_the_user_has_made_a_request() {
    let server = Server::start();
    let session = server.session("viewer").await;
    let other = server.session("editor").await;
    server
        .sql(
            "INSERT INTO print_request
                 (requester_id, title, notes, quantity, priority, status, created_at, updated_at)
             SELECT id, 'Benchy', '', 1, 'normal', 'submitted', created_at, created_at
             FROM user WHERE username = 'viewer'",
        )
        .await;

    let me = server.me(&session).await;

    assert_eq!(me.json()["has_requests"], true);
    assert_eq!(me.json()["requester"], false);
    assert!(settings(&me).contains(&"new_photo email on".to_owned()));
    assert_eq!(server.me(&other).await.json()["has_requests"], false);
}

/// The settings saved in the app win over the environment. An empty one counts as not set.
#[tokio::test]
async fn it_shows_the_server_s_time_zone_currency_and_whether_it_sends_email() {
    let server = Server::start_with(&[
        ("TZ", " America/Chicago "),
        ("CURRENCY", "eur"),
        ("SMTP_HOST", "smtp.example.com"),
    ]);
    let session = server.session("viewer").await;
    let shown = async || {
        let me = server.me(&session).await.json();
        json!([me["time_zone"], me["currency"], me["email_set_up"]])
    };
    let save = async |time_zone: &str, currency: &str, smtp_host: &str| {
        let now = "2026-11-01 08:00:00.000000";
        server
            .sql(&format!(
                "INSERT OR REPLACE INTO setting (key, value, secret, updated_at) VALUES
                 ('tz', '{time_zone}', 0, '{now}'), ('currency', '{currency}', 0, '{now}'),
                 ('smtp_host', '{smtp_host}', 0, '{now}')"
            ))
            .await;
    };

    assert_eq!(shown().await, json!(["America/Chicago", "EUR", true]));
    save("Europe/Paris", "GBP", "").await;
    assert_eq!(shown().await, json!(["Europe/Paris", "GBP", false]));
    save("", "", "mail.example.com").await;
    assert_eq!(shown().await, json!(["UTC", "USD", true]));
}

#[tokio::test]
async fn it_shows_whether_the_user_has_a_phone_that_gets_notifications() {
    let server = Server::start();
    let session = server.session("viewer").await;
    let registered = async || server.me(&session).await.json()["phone_registered"].clone();
    assert_eq!(registered().await, false);

    server
        .sql(
            "INSERT INTO device (id, name, token_hash, created_at, user_id)
             SELECT 'phone', 'Pixel', 'hash', created_at, id FROM user;
             INSERT INTO push_endpoint (device_id, route, endpoint, registered_at, failures)
             VALUES ('phone', 'fcm', 'token', '2026-11-01 08:00:00.000000', 0)",
        )
        .await;
    assert_eq!(registered().await, true);

    server
        .sql("UPDATE device SET revoked_at = created_at")
        .await;
    assert_eq!(registered().await, false);
    // A phone that belongs to no one.
    server
        .sql("UPDATE device SET revoked_at = NULL, user_id = NULL")
        .await;
    assert_eq!(registered().await, false);
}

/// Tokens act for no user, so they have no account.
#[tokio::test]
async fn it_is_for_signed_in_users_only() {
    let server = Server::start_with(&[("ADMIN_TOKEN", "an-admin-token")]);
    let machine = server.machine_token("admin").await;
    server.store_device_token("rcd_phone").await;
    let requests = [
        (Method::GET, ME),
        (Method::PATCH, ME),
        (Method::POST, CHANGE_PASSWORD),
    ];

    for (method, path) in requests {
        for token in ["an-admin-token", machine.as_str(), "rcd_phone"] {
            let request = server.request(method.clone(), path).bearer_auth(token);
            let answer = send(request.json(&json!({}))).await;
            assert_eq!(answer.status, 403, "{method} {path} {token}");
            let detail = r#"{"detail":"only signed-in users can use this endpoint"}"#;
            assert_eq!(answer.text, detail);
        }
        let request = server.request(method.clone(), path).json(&json!({}));
        assert_eq!(send(request).await.status, 401, "{method} {path}");
    }
}

// --- The email address -------------------------------------------------------------------------

#[tokio::test]
async fn a_user_sets_and_clears_their_own_address() {
    let server = Server::start();
    let session = server.session("viewer").await;
    server.session("editor").await;
    let longest = format!("{}@example.com", "a".repeat(242));

    for (sent, stored) in [
        (json!("  sam@example.com "), json!("sam@example.com")),
        (
            json!("\u{a0}sam@example.com\u{1f}"),
            json!("sam@example.com"),
        ),
        (json!(""), json!(null)),
        (json!(longest), json!(longest)),
        (json!(null), json!(null)),
        (json!("æ+1@b.c.d"), json!("æ+1@b.c.d")),
        (json!("  "), json!(null)),
    ] {
        let answer = change(&server, &session, &json!({"email": sent})).await;
        assert_eq!(answer.status, 200, "{sent}");
        assert_eq!(answer.json()["email"], stored, "{sent}");
        assert_eq!(server.me(&session).await.json()["email"], stored, "{sent}");
    }
    let others = "SELECT count(*) FROM user WHERE username = 'editor' AND email IS NULL";
    assert_eq!(server.count(others).await, 1);
}

#[tokio::test]
async fn an_address_needs_one_at_sign_and_a_dot_in_the_domain() {
    let server = Server::start();
    let session = server.session("viewer").await;
    change(&server, &session, &json!({"email": "sam@example.com"})).await;
    let too_long = format!("{}@example.com", "a".repeat(243));

    for address in [
        "no-at-sign.example.com",
        "two@at@example.com",
        "sam@localhost",
        "@example.com",
        "sam@",
        "sam@.com",
        "sam@example.",
        "sam@example..com",
        "sam smith@example.com",
        "sam@exa\u{a0}mple.com",
        "sam\u{1c}s@example.com",
        too_long.as_str(),
    ] {
        let answer = change(&server, &session, &json!({"email": address})).await;
        assert_eq!(answer.status, 422, "{address}");
        let detail =
            r#"{"detail":"use an email address like name@example.com, at most 254 characters"}"#;
        assert_eq!(answer.text, detail);
    }
    let me = server.me(&session).await.json();
    assert_eq!(me["email"], "sam@example.com");
}

// --- Notification settings ---------------------------------------------------------------------

fn choice(kind: &str, channel: &str, on: bool) -> Value {
    json!({"kind": kind, "channel": channel, "on": on})
}

#[tokio::test]
async fn a_user_chooses_what_to_be_told_on_each_channel() {
    let server = Server::start();
    let session = server.session("admin").await;
    let someone_else = server.session("editor").await;
    change(&server, &session, &json!({"email": "sam@example.com"})).await;

    let choices = json!({"notifications": [
        choice("new_request", "email", false),
        choice("low_stock", "phone", false),
        // The last of two counts.
        choice("suggestion", "email", false),
        choice("suggestion", "email", true),
    ]});
    let answer = change(&server, &session, &choices).await;

    assert_eq!(answer.status, 200);
    let expected = [
        "new_request email off*",
        "new_request phone on",
        "low_stock email off",
        "low_stock phone off*",
        "suggestion email on*",
        "suggestion phone on",
        "nearly_out email off",
        "nearly_out phone on",
        "almost_gone email off",
        "almost_gone phone on",
        "backup_failed email off",
        "backup_failed phone on",
    ];
    assert_eq!(settings(&answer), expected);
    // What isn't given stays.
    assert_eq!(answer.json()["email"], "sam@example.com");

    let again = json!({"notifications": [choice("new_request", "email", true)]});
    let answer = change(&server, &session, &again).await;
    assert_eq!(settings(&answer)[0], "new_request email on*");
    assert_eq!(settings(&answer)[1..], expected[1..]);
    assert_eq!(settings(&server.me(&session).await), settings(&answer));
    let others = settings(&server.me(&someone_else).await);
    assert!(!others.iter().any(|setting| setting.contains('*')));
}

#[tokio::test]
async fn a_kind_outside_the_role_is_refused_and_nothing_changes() {
    let server = Server::start();
    let session = server.session("viewer").await;

    let body = json!({
        "email": "sam@example.com",
        "notifications": [choice("low_stock", "email", true), choice("new_request", "email", true)],
    });
    let answer = change(&server, &session, &body).await;

    assert_eq!(answer.status, 403);
    assert_eq!(
        answer.text,
        r#"{"detail":"you can't choose that notification"}"#
    );
    let me = server.me(&session).await;
    assert_eq!(me.json()["email"], Value::Null);
    assert!(!settings(&me).iter().any(|setting| setting.contains('*')));
}

/// A choice stays when the role changes, and counts again when it changes back.
#[tokio::test]
async fn a_choice_is_kept_while_the_role_may_not_make_it() {
    let server = Server::start();
    let session = server.session("editor").await;
    let choices = json!({"notifications": [choice("new_request", "email", true)]});
    change(&server, &session, &choices).await;

    server.sql("UPDATE user SET role = 'viewer'").await;
    assert_eq!(settings(&server.me(&session).await).len(), 6);
    server.sql("UPDATE user SET role = 'editor'").await;

    let settings = settings(&server.me(&session).await);
    assert_eq!(settings[0], "new_request email on*");
}

// --- The password ------------------------------------------------------------------------------

#[tokio::test]
async fn changing_the_password_ends_the_user_s_other_sessions() {
    let server = Server::start();
    let here = server.signed_in("alice", "viewer").await;
    let elsewhere = session_in(&server.sign_in("alice", PASSWORD).await);
    let someone_else = server.signed_in("bob", "viewer").await;
    let past = "2026-11-01 08:00:00.000000";
    server
        .sql(&format!("UPDATE user SET password_changed_at = '{past}'"))
        .await;

    let answer = change_password(&server, &here, PASSWORD, NEW_PASSWORD).await;

    assert_snapshot!(answer.summary());
    assert_eq!(server.me(&here).await.status, 200);
    assert_eq!(server.me(&elsewhere).await.status, 401);
    assert_eq!(server.me(&someone_else).await.status, 200);
    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 401);
    assert_eq!(server.sign_in("alice", NEW_PASSWORD).await.status, 200);
    let stored = "SELECT password_hash FROM user WHERE username = 'alice'";
    let stored = server.value(stored).await.unwrap();
    assert!(
        stored.starts_with("$argon2id$v=19$m=65536,t=3,p=4$"),
        "{stored}"
    );
    let changed =
        format!("SELECT group_concat(username) FROM user WHERE password_changed_at > '{past}'");
    assert_eq!(server.value(&changed).await.as_deref(), Some("alice"));
    assert!(!server.program.log().contains(NEW_PASSWORD));
}

#[tokio::test]
async fn changing_the_password_needs_the_current_one_and_a_good_new_one() {
    let server = Server::start();
    let session = server.signed_in("alice", "viewer").await;

    let wrong = change_password(&server, &session, "wrong password!", NEW_PASSWORD).await;
    assert_eq!(wrong.status, 403);
    assert_eq!(wrong.text, r#"{"detail":"current password is wrong"}"#);
    // The current one is looked at first.
    let both = change_password(&server, &session, "wrong password!", "short").await;
    assert_eq!(both.text, wrong.text);
    let short = change_password(&server, &session, PASSWORD, "elevenchars").await;
    assert_eq!(short.status, 422);
    let detail = r#"{"detail":"passwords must be 12 to 256 characters"}"#;
    assert_eq!(short.text, detail);

    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 200);
}

/// Twelve characters, however many bytes.
#[tokio::test]
async fn a_password_may_have_any_characters() {
    let server = Server::start();
    let session = server.signed_in("alice", "viewer").await;
    let password = "påsswörd 黒 🔑";
    assert_eq!(password.chars().count(), 12);

    let answer = change_password(&server, &session, PASSWORD, password).await;

    assert_eq!(answer.status, 204);
    assert_eq!(server.sign_in("alice", password).await.status, 200);
}

/// The throttle on signing in counts these too.
#[tokio::test]
async fn wrong_current_passwords_are_throttled() {
    let server = Server::start();
    let session = server.signed_in("alice", "viewer").await;
    for _ in 0..5 {
        change_password(&server, &session, "wrong password!", NEW_PASSWORD).await;
    }

    let blocked = change_password(&server, &session, PASSWORD, NEW_PASSWORD).await;

    assert_eq!(blocked.status, 429);
    let detail = r#"{"detail":"too many failed attempts; try again later"}"#;
    assert_eq!(blocked.text, detail);
    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 429);
}

#[tokio::test]
async fn wrong_current_passwords_at_the_same_moment_are_limited_too() {
    let server = Server::start();
    let session = server.signed_in("alice", "viewer").await;
    let body = json!({"current_password": "wrong password!", "new_password": NEW_PASSWORD});
    let guess = |_| {
        server
            .write(Method::POST, CHANGE_PASSWORD, &session)
            .json(&body)
    };

    let guesses = send_together((0..40).map(guess)).await;

    assert_eq!(guesses, [[403].repeat(5), [429].repeat(35)].concat());
}

/// A new password that is too short is another mistake than a wrong current one.
#[tokio::test]
async fn a_right_current_password_does_not_count_as_a_wrong_one() {
    let server = Server::start();
    let session = server.signed_in("alice", "viewer").await;

    for _ in 0..21 {
        let answer = change_password(&server, &session, PASSWORD, "short").await;
        assert_eq!(answer.status, 422);
    }

    assert_eq!(server.sign_in("alice", PASSWORD).await.status, 200);
}

/// The session's cookie as the app before the rename named it.
#[tokio::test]
async fn a_session_under_the_old_cookie_name_is_signed_out() {
    let server = Server::start();
    let session = server.session("viewer").await;
    assert_eq!(server.me(&session).await.status, 200);

    let old = cookie(&session).replace("rc_session", "ft_session");
    let answer = send(server.get(ME).header("Cookie", old)).await;

    assert_eq!(answer.status, 401);
    let kept = format!(
        "SELECT count(*) FROM session WHERE token_hash = '{}'",
        hash(&session)
    );
    assert_eq!(server.count(&kept).await, 1);
}
