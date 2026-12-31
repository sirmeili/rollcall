//! First-start setup, `/api/v1/setup`: on the LAN only, with the setup code from the log, and
//! closed for good once an Admin exists (ADR-0008).

mod support;

use std::fs;

use insta::{assert_json_snapshot, assert_snapshot};
use nix::sys::signal::Signal;
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::{PASSWORD, WRITES, session_in};
use support::server::Server;

const SETUP: &str = "/api/v1/setup";
const SALT: &str = "0a1B2C3D4E5F60718293A4B5C6D7E8F9";

/// The setup codes in a log, in order.
fn codes(log: &str) -> Vec<String> {
    log.split("setup code: ")
        .skip(1)
        .map(|rest| rest.lines().next().unwrap().to_owned())
        .collect()
}

/// A new server and the code its log shows.
fn start(settings: &[(&str, &str)]) -> (Server, String) {
    let server = Server::start_with(settings);
    let codes = codes(&server.program.log());
    assert_eq!(codes.len(), 1, "{codes:?}");
    (server, codes[0].clone())
}

async fn status(server: &Server) -> Answer {
    send(server.get(SETUP)).await
}

/// Finish setup, with some fields besides or in place of the usual ones.
async fn finish(server: &Server, code: &str, fields: Value) -> Answer {
    let mut body = json!({"code": code, "username": "frank", "password": PASSWORD});
    for (name, value) in fields.as_object().unwrap() {
        body[name] = value.clone();
    }
    let request = server.request(Method::POST, SETUP);
    send(request.header(WRITES.0, WRITES.1).json(&body)).await
}

// --- The code ----------------------------------------------------------------------------------

/// The deployment guide and the release checklist look for this line.
#[tokio::test]
async fn the_log_shows_a_code_that_is_easy_to_read_and_type() {
    let (server, code) = start(&[]);

    let line = "First-start setup is open. Open the web app from your LAN and enter the setup \
                code: ";
    assert!(server.program.log().contains(line));
    let groups: Vec<&str> = code.split('-').collect();
    assert_eq!(groups.len(), 3, "{code}");
    for group in groups {
        assert_eq!(group.len(), 4, "{code}");
        // No I, L, O, U, 0 or 1.
        let readable = "ABCDEFGHJKMNPQRSTVWXYZ23456789";
        assert!(group.chars().all(|letter| readable.contains(letter)));
    }
}

#[tokio::test]
async fn each_start_makes_a_new_code_until_an_admin_exists() {
    let (first, old_code) = start(&[]);
    let folder = tempfile::tempdir().unwrap();
    let mut first = first;
    first.program.signal(Signal::SIGTERM);
    first.program.wait_for_exit();
    let database = "rollcall.db";
    let copy = |from: &std::path::Path, to: &std::path::Path| {
        fs::copy(from.join(database), to.join(database)).unwrap()
    };
    copy(first.program.folder.path(), folder.path());

    let mut second = Server::start_in(folder, &[]);
    let new_code = codes(&second.program.log())[0].clone();
    assert_ne!(new_code, old_code);
    assert_eq!(finish(&second, &old_code, json!({})).await.status, 403);
    assert_eq!(finish(&second, &new_code, json!({})).await.status, 201);

    second.program.signal(Signal::SIGTERM);
    second.program.wait_for_exit();
    let folder = tempfile::tempdir().unwrap();
    copy(second.program.folder.path(), folder.path());
    let third = Server::start_in(folder, &[]);
    assert!(!third.program.log().contains("setup"));
    assert_snapshot!(status(&third).await.text, @r#"{"open":false,"time_zone_needed":false,"kdf_salt_needed":false}"#);
    // Without a code, none is the right one, but that isn't looked at.
    assert_eq!(finish(&third, "", json!({})).await.status, 422);
    assert_eq!(finish(&third, "-", json!({})).await.status, 409);
}

// --- Finishing setup ---------------------------------------------------------------------------

#[tokio::test]
async fn it_makes_the_admin_signs_them_in_and_closes() {
    let (server, code) = start(&[]);
    let open = r#"{"open":true,"time_zone_needed":true,"kdf_salt_needed":true}"#;
    assert_eq!(status(&server).await.text, open);

    let fields = json!({"username": " Frank", "time_zone": " America/Chicago", "kdf_salt": SALT});
    let answer = finish(&server, &code, fields).await;

    assert_eq!(answer.status, 201);
    assert_json_snapshot!(answer.json());
    let session = session_in(&answer);
    assert_eq!(server.me(&session).await.json(), answer.json());
    assert_eq!(server.sign_in("frank", PASSWORD).await.status, 200);
    let closed = r#"{"open":false,"time_zone_needed":false,"kdf_salt_needed":false}"#;
    assert_eq!(status(&server).await.text, closed);

    // Closed for good: the same code can't make a second Admin.
    let again = finish(&server, &code, json!({"username": "mallory"})).await;
    assert_eq!(again.status, 409);
    assert_eq!(
        again.text,
        r#"{"detail":"setup is closed: an admin exists"}"#
    );

    let saved = "SELECT group_concat(key || ' ' || secret || ' ' || updated_by, ', ')
                 FROM (SELECT * FROM setting ORDER BY key)";
    let saved = server.value(saved).await.unwrap();
    assert_eq!(saved, "bambu_kdf_salt 1 1, tz 0 1");
    let log = server.program.log();
    assert!(!log.contains(PASSWORD) && !log.contains(SALT) && !log.contains(&session));
    assert_eq!(log.matches(&code).count(), 1);
}

/// It is stored sealed, with the key that the server made or the one it was given. The Python
/// server opens it, and hands it to phones.
#[rstest]
#[case::the_key_file(&[])]
#[case::the_setting(&[("SETTINGS_KEY", "dGhlIHNldHRpbmdzIGtleSBvZiBhIDEuNC4wIHRlc3Q=")])]
#[tokio::test]
async fn the_tag_key_constant_is_stored_sealed(#[case] settings: &[(&str, &str)]) {
    let (server, code) = start(settings);

    let made = finish(&server, &code, json!({"kdf_salt": SALT})).await;

    assert_eq!(made.status, 201);
    let sealed = "SELECT value FROM setting WHERE key = 'bambu_kdf_salt'";
    let sealed = server.value(sealed).await.unwrap();
    assert!(sealed.starts_with("v1:"), "{sealed}");
    assert!(!sealed.to_uppercase().contains(&SALT.to_uppercase()));
    server.store_device_token("rcd_phone").await;
    let provisioning = server.get("/api/v1/devices/provisioning");
    let given = send(provisioning.bearer_auth("rcd_phone")).await.json();
    assert_eq!(given["kdf_salt"], SALT.to_uppercase());
}

/// What `.env` sets isn't asked for, and what is sent for it anyway isn't saved.
#[tokio::test]
async fn starter_settings_that_are_set_are_left_alone() {
    let (server, code) = start(&[("TZ", "America/Chicago"), ("BAMBU_KDF_SALT", SALT)]);
    let none_needed = r#"{"open":true,"time_zone_needed":false,"kdf_salt_needed":false}"#;
    assert_eq!(status(&server).await.text, none_needed);

    let fields = json!({"time_zone": "Mars/Olympus", "kdf_salt": "not hex"});
    let answer = finish(&server, &code, fields).await;

    assert_eq!(answer.status, 201);
    assert_eq!(answer.json()["time_zone"], "America/Chicago");
    assert_eq!(server.count("SELECT count(*) FROM setting").await, 0);
}

/// Also empty, TZ counts as set. Settings saved in the app before setup count too.
#[tokio::test]
async fn starter_settings_are_needed_only_while_nothing_set_them() {
    let (server, _) = start(&[("TZ", ""), ("BAMBU_KDF_SALT", " ")]);
    let salt_needed = r#"{"open":true,"time_zone_needed":false,"kdf_salt_needed":true}"#;
    assert_eq!(status(&server).await.text, salt_needed);

    server
        .sql(
            "INSERT INTO setting (key, value, secret, updated_at)
             VALUES ('bambu_kdf_salt', '', 1, '2026-11-01 08:00:00.000000')",
        )
        .await;
    let none_needed = r#"{"open":true,"time_zone_needed":false,"kdf_salt_needed":false}"#;
    assert_eq!(status(&server).await.text, none_needed);
}

#[tokio::test]
async fn blank_starter_settings_are_left_unset() {
    let (server, code) = start(&[]);

    let answer = finish(&server, &code, json!({"time_zone": "  ", "kdf_salt": ""})).await;

    assert_eq!(answer.status, 201);
    assert_eq!(answer.json()["time_zone"], "UTC");
    assert_eq!(server.count("SELECT count(*) FROM setting").await, 0);
}

#[tokio::test]
async fn the_code_may_be_typed_in_lower_case_with_spaces_or_no_dashes() {
    let (server, code) = start(&[]);
    let typed = format!(
        " {} ",
        code.to_lowercase().replacen('-', "", 1).replace('-', " ")
    );

    assert_eq!(finish(&server, &typed, json!({})).await.status, 201);
}

#[tokio::test]
async fn an_admin_made_another_way_closes_it_and_a_viewer_does_not() {
    let (server, code) = start(&[]);
    server.user("frank", "viewer").await;

    let taken = finish(&server, &code, json!({})).await;
    assert_eq!(taken.status, 422);
    let problem = r#"{"detail":{"problems":{"username":"that username is taken"}}}"#;
    assert_eq!(taken.text, problem);

    server.user("boss", "admin").await;
    assert_eq!(status(&server).await.json()["open"], false);
    let closed = finish(&server, &code, json!({"username": "other"})).await;
    assert_eq!(closed.status, 409);
}

#[tokio::test]
async fn every_problem_is_told_at_once_without_repeating_a_value() {
    let (server, code) = start(&[]);

    let fields = json!({
        "username": "x!", "password": "too-short", "time_zone": "Mars/Olympus",
        "kdf_salt": "not-hex-zz",
    });
    let answer = finish(&server, &code, fields).await;

    assert_eq!(answer.status, 422);
    assert_snapshot!(answer.text);
    // An odd number of digits, and one pair too many.
    for salt in ["ABC".to_owned(), "AB".repeat(65)] {
        let answer = finish(&server, &code, json!({"kdf_salt": salt})).await;
        assert_eq!(answer.status, 422, "{salt}");
    }
    for time_zone in ["america/chicago", "EST ", "/UTC", "Nowhere"] {
        let answer = finish(
            &server,
            &code,
            json!({"time_zone": time_zone, "username": "x"}),
        )
        .await;
        let bad = answer.json()["detail"]["problems"]["time_zone"].is_string();
        assert_eq!(bad, time_zone != "EST ", "{time_zone}");
    }
    assert_eq!(status(&server).await.json()["open"], true);
    assert_eq!(server.count("SELECT count(*) FROM user").await, 0);
}

// --- Security ----------------------------------------------------------------------------------

/// From outside the LAN it is as if it didn't exist.
#[tokio::test]
async fn it_is_hidden_from_the_internet() {
    let (server, code) = start(&[]);
    let body = json!({"code": code, "username": "frank", "password": PASSWORD});
    let forwarded = ("X-Forwarded-For", "203.0.113.7");

    let asked = send(server.get(SETUP).header(forwarded.0, forwarded.1)).await;
    let request = server.request(Method::POST, SETUP).json(&body);
    let request = request.header(WRITES.0, WRITES.1);
    let sent = send(request.header(forwarded.0, forwarded.1)).await;

    for answer in [asked, sent] {
        assert_eq!(answer.status, 404);
        assert_eq!(answer.text, r#"{"detail":"Not Found"}"#);
    }
    assert_eq!(status(&server).await.json()["open"], true);
}

#[tokio::test]
async fn it_needs_the_write_header() {
    let (server, code) = start(&[]);
    let body = json!({"code": code, "username": "frank", "password": PASSWORD});

    let answer = send(server.request(Method::POST, SETUP).json(&body)).await;

    assert_eq!(answer.status, 403);
    assert_eq!(
        answer.text,
        r#"{"detail":"missing x-requested-with header"}"#
    );
}

/// Wrong codes are throttled like wrong passwords, but apart from them.
#[tokio::test]
async fn wrong_codes_are_refused_and_throttled() {
    let (server, code) = start(&[]);
    for _ in 0..5 {
        let wrong = finish(&server, "WRONG-CODE-HERE", json!({})).await;
        assert_eq!(wrong.status, 403);
        assert_eq!(wrong.text, r#"{"detail":"the setup code is wrong"}"#);
    }

    // The right one waits too.
    let blocked = finish(&server, &code, json!({})).await;

    assert_eq!(blocked.status, 429);
    let detail = r#"{"detail":"too many wrong setup codes; try again later"}"#;
    assert_eq!(blocked.text, detail);
    assert_eq!(server.sign_in("setup", PASSWORD).await.status, 401);
    let log = server.program.log();
    let noted = "first-start setup: a wrong setup code was entered";
    assert_eq!(log.matches(noted).count(), 5);
    assert!(!log.contains("WRONG-CODE-HERE") && !log.contains(PASSWORD));
}

/// Two people who finish setup at the same moment: only one becomes the Admin.
#[tokio::test]
async fn setup_is_finished_once() {
    let (server, code) = start(&[]);

    let (first, second) = tokio::join!(
        finish(&server, &code, json!({"username": "frank"})),
        finish(&server, &code, json!({"username": "mallory"})),
    );

    let mut statuses = [first.status, second.status];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 409]);
    assert_eq!(server.count("SELECT count(*) FROM user").await, 1);
}
