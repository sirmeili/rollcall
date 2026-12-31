//! Scanners and phones: adding them, their tokens, what they report, and what one gets when it
//! is paired.

mod support;

use insta::{assert_json_snapshot, assert_snapshot};
use reqwest::Method;
use rstest::rstest;
use serde_json::{Value, json};
use support::answer::{Answer, send, send_together};
use support::callers::{cookie, hash, time_from_now};
use support::program::ADMIN_TOKEN;
use support::server::Server;

const DEVICES: &str = "/api/v1/devices";
const MINE: &str = "/api/v1/devices/mine";
const HEARTBEAT: &str = "/api/v1/devices/heartbeat";
const UNLINK: &str = "/api/v1/devices/unlink";
const PROVISIONING: &str = "/api/v1/devices/provisioning";
const OUTSIDE: (&str, &str) = ("X-Forwarded-For", "203.0.113.7");
/// Made up; the real constant is never in the repo.
const SALT: &str = "00112233445566778899AABBCCDDEEFF";
/// What differs on every run.
const DIFFERENT: [&str; 3] = ["token", "created_at", "last_seen_at"];

async fn as_admin(server: &Server, method: Method, path: &str) -> Answer {
    send(server.request(method, path).bearer_auth(ADMIN_TOKEN)).await
}

async fn add(server: &Server, body: &Value) -> Answer {
    let request = server.request(Method::POST, DEVICES).json(body);
    send(request.bearer_auth(ADMIN_TOKEN)).await
}

/// Add a scanner. Returns its token.
async fn paired(server: &Server, id: &str) -> String {
    let added = add(server, &json!({"id": id, "name": "Shelf"})).await;
    assert_eq!(added.status, 201, "{}", added.text);
    token_in(&added)
}

fn token_in(answer: &Answer) -> String {
    answer.json()["token"].as_str().unwrap().to_owned()
}

fn id_in(answer: &Answer) -> String {
    answer.json()["id"].as_str().unwrap().to_owned()
}

async fn revoke(server: &Server, id: &str) -> Answer {
    as_admin(server, Method::POST, &format!("{DEVICES}/{id}/revoke")).await
}

async fn rotate(server: &Server, id: &str) -> Answer {
    as_admin(server, Method::POST, &format!("{DEVICES}/{id}/rotate")).await
}

async fn delete(server: &Server, id: &str) -> Answer {
    as_admin(server, Method::DELETE, &format!("{DEVICES}/{id}")).await
}

async fn listed(server: &Server) -> Answer {
    let listed = as_admin(server, Method::GET, DEVICES).await;
    assert_eq!(listed.status, 200, "{}", listed.text);
    listed
}

async fn one_listed(server: &Server, id: &str) -> Value {
    let all = listed(server).await.json();
    let found = all.as_array().unwrap().iter().find(|it| it["id"] == id);
    found.unwrap_or_else(|| panic!("no {id} in {all}")).clone()
}

async fn beat(server: &Server, token: &str, body: &Value) -> Answer {
    let request = server.request(Method::POST, HEARTBEAT).json(body);
    send(request.bearer_auth(token)).await
}

/// Whether a token still counts: the status of a heartbeat.
async fn works(server: &Server, token: &str) -> u16 {
    let body = json!({"fw_version": "0.3.1", "queue_length": 2});
    beat(server, token, &body).await.status
}

async fn unlink(server: &Server, token: &str) -> Answer {
    send(server.request(Method::POST, UNLINK).bearer_auth(token)).await
}

async fn provisioning(server: &Server, token: &str) -> Answer {
    send(server.get(PROVISIONING).bearer_auth(token)).await
}

async fn set_up(server: &Server, session: &str, body: &Value) -> Answer {
    send(server.write(Method::POST, MINE, session).json(body)).await
}

/// Set up the user's phone. Returns its ID and token.
async fn own_phone(server: &Server, session: &str) -> (String, String) {
    let made = set_up(server, session, &json!({"name": "Pixel 9"})).await;
    assert_eq!(made.status, 201, "{}", made.text);
    (id_in(&made), token_in(&made))
}

/// Give a phone a push endpoint, as registering it does.
async fn give_endpoint(server: &Server, id: &str) {
    server
        .sql(&format!(
            "INSERT INTO push_endpoint (device_id, route, endpoint, registered_at, failures)
             VALUES ('{id}', 'fcm', 'a-token', {now}, 0)",
            now = time_from_now("+0 days"),
        ))
        .await;
}

async fn endpoints(server: &Server) -> i64 {
    server.count("SELECT count(*) FROM push_endpoint").await
}

/// An event that names the device. Its spool is not there, as it doesn't matter here.
async fn give_history(server: &Server, id: &str) {
    server
        .sql(&format!(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO event
                 (id, spool_id, type, source, device_id, occurred_at, recorded_at, flagged)
             VALUES ('10000000000040008000000000000001', 1, 'received', 'scanner', '{id}',
                     {now}, {now}, 0)",
            now = time_from_now("+0 days"),
        ))
        .await;
}

/// What was asked, and the status and body of the answer.
fn told(asked: impl std::fmt::Display, answer: &Answer) -> String {
    let asked = asked.to_string();
    let asked = if asked.len() > 200 { "(long)" } else { &asked };
    format!("{asked}\n{} {}\n\n", answer.status, answer.text)
}

// --- Adding, listing and revoking --------------------------------------------------------------

#[tokio::test]
async fn an_admin_adds_a_scanner_and_gets_its_token_once() {
    let server = Server::start();

    let added = add(&server, &json!({"id": "scanner-1", "name": "  Shelf "})).await;
    paired(&server, "a-scanner").await;

    assert_eq!(added.status, 201);
    assert_json_snapshot!(added.json_without(&DIFFERENT));
    let token = token_in(&added);
    assert!(token.starts_with("rcd_") && token.len() == 47, "{token}");
    let stored = server.value("SELECT token_hash FROM device WHERE id = 'scanner-1'");
    assert_eq!(stored.await, Some(hash(&token)));
    let list = listed(&server).await;
    assert_json_snapshot!(list.json_without(&DIFFERENT));
    assert!(!list.text.contains("token"), "{}", list.text);
    assert!(!server.program.log().contains(&token));
}

#[tokio::test]
async fn what_is_wrong_with_a_new_scanner_is_told() {
    let server = Server::start();
    paired(&server, "scanner-1").await;

    let mut said = String::new();
    for body in [
        json!({}),
        json!({"id": "Has Spaces", "name": ""}),
        json!({"id": "-a", "name": 1}),
        json!({"id": 1, "name": null}),
        json!({"id": "", "name": "a", "owner": "bob"}),
        json!({"id": "a".repeat(65), "name": "a"}),
        json!({"id": "a\n", "name": "a"}),
        json!({"id": "é", "name": "é".repeat(101)}),
        json!({"id": "scanner-1", "name": "Again"}),
    ] {
        said += &told(&body, &add(&server, &body).await);
    }
    assert_snapshot!(said);
    let longest = json!({"id": "a".repeat(64), "name": "é".repeat(100)});
    assert_eq!(add(&server, &longest).await.status, 201);
}

/// Two at once with the same ID: one is added.
#[tokio::test]
async fn an_id_is_given_once() {
    let server = Server::start();
    let request = || {
        let request = server.request(Method::POST, DEVICES);
        let request = request.json(&json!({"id": "scanner-1", "name": "Shelf"}));
        request.bearer_auth(ADMIN_TOKEN)
    };

    assert_eq!(send(request()).await.status, 201);
    assert_eq!(send_together([request(), request()]).await, [409, 409]);
}

#[tokio::test]
async fn a_revoked_scanner_is_refused_and_stays_listed() {
    let server = Server::start();
    let token = paired(&server, "scanner-1").await;
    give_endpoint(&server, "scanner-1").await;
    assert_eq!(works(&server, &token).await, 204);

    let revoked = revoke(&server, "scanner-1").await;

    assert_eq!((revoked.status, revoked.text.as_str()), (204, ""));
    assert_eq!(works(&server, &token).await, 401);
    assert_eq!(endpoints(&server).await, 0);
    let device = one_listed(&server, "scanner-1").await;
    assert_eq!(device["revoked"], true);
    assert_eq!(device["online"], false);
    // Doing it again changes nothing.
    let when = "SELECT revoked_at FROM device";
    let first = server.value(when).await;
    assert_eq!(revoke(&server, "scanner-1").await.status, 204);
    assert_eq!(server.value(when).await, first);
}

#[tokio::test]
async fn a_new_token_replaces_the_old_one_and_ends_a_revocation() {
    let server = Server::start();
    let first = paired(&server, "scanner-1").await;
    give_history(&server, "scanner-1").await;

    let rotated = rotate(&server, "scanner-1").await;

    assert_eq!(rotated.status, 200);
    assert_json_snapshot!(rotated.json_without(&DIFFERENT));
    let second = token_in(&rotated);
    assert!(second.starts_with("rcd_") && second != first);
    assert_eq!(works(&server, &first).await, 401);
    assert_eq!(works(&server, &second).await, 204);

    revoke(&server, "scanner-1").await;
    let rotated = rotate(&server, "scanner-1").await;
    assert_eq!(rotated.json()["revoked"], false);
    assert_eq!(works(&server, &token_in(&rotated)).await, 204);
    assert_eq!(works(&server, &second).await, 401);
}

/// Only one that is revoked and did nothing. Deleting never revokes.
#[tokio::test]
async fn only_a_revoked_scanner_without_history_is_deleted() {
    let server = Server::start();
    let mut tokens = Vec::new();
    for id in ["active", "unused", "used"] {
        tokens.push(paired(&server, id).await);
    }
    give_history(&server, "used").await;
    revoke(&server, "unused").await;
    revoke(&server, "used").await;
    // As a release before revoking dropped it left it.
    give_endpoint(&server, "unused").await;
    let list = listed(&server).await.json();
    let deletable: Vec<_> = list.as_array().unwrap().iter().collect();
    let deletable: Vec<_> = deletable.iter().map(|it| it["deletable"].clone()).collect();
    assert_eq!(deletable, [false, true, false]);

    let mut said = String::new();
    for id in ["active", "used", "unused", "unused", "nobody"] {
        said += &told(id, &delete(&server, id).await);
    }

    assert_snapshot!(said);
    assert_eq!(works(&server, &tokens[0]).await, 204);
    assert_eq!(endpoints(&server).await, 0);
    let list = listed(&server).await.json();
    assert_eq!(list.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_scanner_that_is_not_there_can_t_be_changed() {
    let server = Server::start();

    let mut said = String::new();
    for path in [
        "nobody/revoke",
        "nobody/rotate",
        "mine/revoke",
        "%FF/rotate",
    ] {
        let path = format!("{DEVICES}/{path}");
        said += &told(&path, &as_admin(&server, Method::POST, &path).await);
    }
    for id in [
        "nobody",
        "a%2520b",
        "mine",
        "heartbeat",
        "unlink",
        "provisioning",
    ] {
        said += &told(id, &delete(&server, id).await);
    }
    assert_snapshot!(said);
}

/// An ID may be the same as a path of another route.
#[tokio::test]
async fn a_scanner_may_be_named_like_another_route() {
    let server = Server::start();
    for id in ["mine", "heartbeat", "unlink", "provisioning"] {
        paired(&server, id).await;

        assert_eq!(rotate(&server, id).await.status, 200, "{id}");
        assert_eq!(revoke(&server, id).await.status, 204, "{id}");
        assert_eq!(delete(&server, id).await.status, 204, "{id}");
    }
    assert_eq!(listed(&server).await.text, "[]");
}

// --- What a scanner reports --------------------------------------------------------------------

#[tokio::test]
async fn a_heartbeat_tells_the_firmware_the_queue_and_that_it_is_online() {
    let server = Server::start();
    let token = paired(&server, "scanner-1").await;
    let device = one_listed(&server, "scanner-1").await;
    assert_eq!(device["online"], false);
    assert_eq!(device["last_seen_at"], Value::Null);

    let answer = beat(
        &server,
        &token,
        &json!({"fw_version": "0.3.1", "queue_length": 2}),
    )
    .await;

    assert_eq!((answer.status, answer.text.as_str()), (204, ""));
    assert_json_snapshot!(listed(&server).await.json_without(&DIFFERENT));
}

#[rstest]
#[case("-14 minutes", true)]
#[case("-16 minutes", false)]
#[tokio::test]
async fn a_scanner_is_online_for_15_minutes(#[case] seen: &str, #[case] online: bool) {
    let server = Server::start();
    paired(&server, "scanner-1").await;
    let seen = time_from_now(seen);
    server
        .sql(&format!("UPDATE device SET last_seen_at = {seen}"))
        .await;

    assert_eq!(one_listed(&server, "scanner-1").await["online"], online);
}

#[tokio::test]
async fn what_is_wrong_with_a_heartbeat_is_told() {
    let server = Server::start();
    let token = paired(&server, "scanner-1").await;

    let mut said = String::new();
    for body in [
        json!({}),
        json!({"fw_version": "", "queue_length": -1}),
        json!({"fw_version": "x".repeat(33), "queue_length": 100_001}),
        json!({"fw_version": 1, "queue_length": "many"}),
        json!({"fw_version": null, "queue_length": null}),
        json!({"fw_version": "1", "queue_length": 1.5}),
        json!({"fw_version": "1", "queue_length": true}),
        json!({"fw_version": "1", "queue_length": [1]}),
        json!({"fw_version": "1", "queue_length": "1.5"}),
        json!({"fw_version": "1", "queue_length": 1e300}),
        json!({"fw_version": "1", "queue_length": 0, "device_id": "scanner-2"}),
        json!([]),
    ] {
        said += &told(&body, &beat(&server, &token, &body).await);
    }
    // Numbers that JSON has and serde_json hasn't.
    for number in [
        "NaN",
        "Infinity",
        "99999999999999999999",
        "-99999999999999999999",
    ] {
        let body = format!(r#"{{"fw_version": "1", "queue_length": {number}}}"#);
        let request = server.request(Method::POST, HEARTBEAT).bearer_auth(&token);
        let request = request.header("Content-Type", "application/json");
        said += &told(&body, &send(request.body(body.clone())).await);
    }
    assert_snapshot!(said);
}

#[rstest]
#[case(json!(100_000), "100000")]
#[case(json!(3.0), "3")]
#[case(json!(" 4 "), "4")]
#[case(json!("5.0"), "5")]
#[case(json!("1_000"), "1000")]
#[tokio::test]
async fn a_queue_s_length_can_be_written_in_several_ways(
    #[case] sent: Value,
    #[case] length: &str,
) {
    let server = Server::start();
    let token = paired(&server, "scanner-1").await;

    let body = json!({"fw_version": "x".repeat(32), "queue_length": sent});
    let answer = beat(&server, &token, &body).await;

    assert_eq!(answer.status, 204, "{}", answer.text);
    let stored = server.value("SELECT queue_length FROM device").await;
    assert_eq!(stored.as_deref(), Some(length));
}

#[tokio::test]
async fn a_scanner_can_revoke_its_own_token() {
    let server = Server::start();
    let token = paired(&server, "scanner-1").await;
    let other = paired(&server, "scanner-2").await;
    give_endpoint(&server, "scanner-1").await;

    let answer = unlink(&server, &token).await;

    assert_eq!((answer.status, answer.text.as_str()), (204, ""));
    assert_eq!(one_listed(&server, "scanner-1").await["revoked"], true);
    assert_eq!(endpoints(&server).await, 0);
    assert_eq!(works(&server, &token).await, 401);
    assert_eq!(unlink(&server, &token).await.status, 401);
    assert_eq!(works(&server, &other).await, 204);
    assert!(!server.program.log().contains(&token));
    // An Admin can give it a new token.
    let new = token_in(&rotate(&server, "scanner-1").await);
    assert_eq!(works(&server, &new).await, 204);
}

/// Phones and scanners that were paired with the releases before.
#[rstest]
#[tokio::test]
async fn a_token_that_1_4_0_gave_still_works(#[values("rcd_", "ftd_")] prefix: &str) {
    let server = Server::start_with(&[("BAMBU_KDF_SALT", SALT)]);
    let token = format!("{prefix}{}", "A".repeat(43));
    server.store_device_token(&token).await;

    assert_eq!(works(&server, &token).await, 204);
    assert_eq!(provisioning(&server, &token).await.status, 200);
    assert_eq!(unlink(&server, &token).await.status, 204);
    assert_eq!(works(&server, &token).await, 401);
}

// --- Who may do what ---------------------------------------------------------------------------

/// A scanner's own routes: only its token counts, and only at home.
#[tokio::test]
async fn a_scanner_s_routes_refuse_everyone_else() {
    let server = Server::start_with(&[("BAMBU_KDF_SALT", SALT)]);
    let scanner = paired(&server, "scanner-1").await;
    let session = server.session("admin").await;
    let machine = server.machine_token("admin").await;
    let (_, disabled) = own_phone(&server, &server.session("editor").await).await;
    let now = time_from_now("+0 days");
    server
        .sql(&format!(
            "UPDATE user SET disabled_at = {now} WHERE username = 'editor'"
        ))
        .await;

    let mut said = String::new();
    for (method, path) in [
        (Method::POST, HEARTBEAT),
        (Method::POST, UNLINK),
        (Method::GET, PROVISIONING),
    ] {
        let request = || server.request(method.clone(), path).json(&json!({}));
        for (who, request) in [
            ("nobody", request()),
            (
                "a session",
                request()
                    .header("Cookie", cookie(&session))
                    .header("X-Requested-With", "rollcall"),
            ),
            ("the admin token", request().bearer_auth(ADMIN_TOKEN)),
            ("a machine", request().bearer_auth(&machine)),
            ("an unknown token", request().bearer_auth("rcd_unknown")),
            ("a disabled user's phone", request().bearer_auth(&disabled)),
            (
                "a scanner outside",
                request().bearer_auth(&scanner).header(OUTSIDE.0, OUTSIDE.1),
            ),
            (
                "the admin token outside",
                request()
                    .bearer_auth(ADMIN_TOKEN)
                    .header(OUTSIDE.0, OUTSIDE.1),
            ),
        ] {
            let answer = send(request).await;
            assert!(!answer.text.contains(SALT), "{who}");
            let refused = answer.header("x-rollcall-refused").unwrap_or("-");
            said += &told(format!("{method} {path} {who}: {refused}"), &answer);
        }
    }
    assert_snapshot!(said);
    assert_eq!(works(&server, &scanner).await, 204);
}

// --- What one gets when it is paired -----------------------------------------------------------

#[tokio::test]
async fn a_scanner_gets_the_tag_key_constant() {
    let server = Server::start_with(&[("BAMBU_KDF_SALT", SALT)]);
    let token = paired(&server, "scanner-1").await;

    let answer = provisioning(&server, &token).await;

    assert_snapshot!(answer.summary());
    assert!(!server.program.log().contains(SALT));
}

#[tokio::test]
async fn without_the_constant_there_is_nothing_to_get() {
    let server = Server::start();
    let token = paired(&server, "scanner-1").await;

    assert_snapshot!(provisioning(&server, &token).await.summary());
}

/// The phone app passes Cloudflare Access with both parts of a service token.
#[tokio::test]
async fn a_phone_gets_the_access_token_if_both_parts_are_set() {
    let id = ("CF_ACCESS_CLIENT_ID", "0123456789abcdef.access");
    let secret = "a1".repeat(32);
    let secret = ("CF_ACCESS_CLIENT_SECRET", secret.as_str());
    for (set, expected) in [
        (
            vec![id, secret],
            json!({"client_id": id.1, "client_secret": secret.1}),
        ),
        (vec![id], Value::Null),
        (vec![secret], Value::Null),
    ] {
        let server = Server::start_with(&[set, vec![("BAMBU_KDF_SALT", SALT)]].concat());
        let token = paired(&server, "scanner-1").await;

        let answer = provisioning(&server, &token).await;

        assert_eq!(answer.json()["access"], expected);
        assert!(!server.program.log().contains(secret.1));
    }
}

/// A Viewer's phone only looks spools up. A phone that is a user's gets phone notifications.
#[tokio::test]
async fn a_phone_is_told_whether_it_records_and_whose_it_is() {
    let server = Server::start_with(&[("BAMBU_KDF_SALT", SALT)]);
    let about = async |token: &str| {
        let answer = provisioning(&server, token).await.json();
        (answer["records"].clone(), answer["user_phone"].clone())
    };
    let shared = paired(&server, "scanner-1").await;
    assert_eq!(about(&shared).await, (json!(true), json!(false)));

    for (role, records) in [("viewer", false), ("editor", true), ("admin", true)] {
        let session = server.session(role).await;
        let (_, token) = own_phone(&server, &session).await;
        assert_eq!(about(&token).await, (json!(records), json!(true)), "{role}");
    }
}

// --- A user's phone ----------------------------------------------------------------------------

#[tokio::test]
async fn a_user_sets_up_their_phone() {
    let server = Server::start();
    let session = server.session("viewer").await;

    let made = set_up(&server, &session, &json!({"name": "  Pixel 9 \n"})).await;

    assert_eq!(made.status, 201);
    assert_json_snapshot!(made.json_without(&["id", "token", "created_at"]));
    let (id, token) = (id_in(&made), token_in(&made));
    let digits = id.strip_prefix("phone-").unwrap();
    assert!(digits.len() == 8 && digits.bytes().all(|it| b"0123456789abcdef".contains(&it)));
    let stored = "SELECT token_hash || ' ' || username FROM device JOIN user ON user.id = user_id";
    let stored = server.value(stored).await;
    assert_eq!(stored, Some(format!("{} viewer", hash(&token))));
    assert_eq!(one_listed(&server, &id).await["owner"], "viewer");
    assert_eq!(works(&server, &token).await, 204);
    assert!(!server.program.log().contains(&token));
}

#[tokio::test]
async fn what_is_wrong_with_a_phone_s_name_is_told() {
    let server = Server::start();
    let session = server.session("editor").await;

    let mut said = String::new();
    for body in [
        json!({}),
        json!({"name": ""}),
        json!({"name": "   "}),
        json!({"name": "x".repeat(61)}),
        json!({"name": "Pixel\n9"}),
        json!({"name": "Pixel\u{0}9"}),
        json!({"name": "Pixel\u{7f}"}),
        json!({"name": 9}),
        json!({"name": "P", "id": "mine"}),
    ] {
        said += &told(&body, &set_up(&server, &session, &body).await);
    }
    assert_snapshot!(said);
    let longest = json!({"name": format!(" {} ", "é".repeat(60))});
    assert_eq!(set_up(&server, &session, &longest).await.status, 201);
}

/// Away from home the server says so, once the name is right.
#[tokio::test]
async fn a_phone_is_set_up_only_on_the_home_network() {
    let server = Server::start();
    let session = server.session("editor").await;
    let away = |body: Value| {
        let request = server.write(Method::POST, MINE, &session).json(&body);
        send(request.header(OUTSIDE.0, OUTSIDE.1))
    };

    assert_snapshot!(away(json!({"name": "Pixel"})).await.summary());
    assert_eq!(away(json!({})).await.status, 422);
    assert_eq!(listed(&server).await.text, "[]");
}

#[tokio::test]
async fn a_user_has_at_most_5_phones() {
    let server = Server::start();
    let session = server.session("editor").await;
    let (_, first) = own_phone(&server, &session).await;
    for _ in 0..3 {
        own_phone(&server, &session).await;
    }
    let request = || server.write(Method::POST, MINE, &session);
    let request = || request().json(&json!({"name": "Pixel"}));
    assert_eq!(send(request()).await.status, 201);

    let refused = send(request()).await;

    assert_snapshot!(told("a 6th", &refused));
    // Another user has their own.
    own_phone(&server, &server.session("viewer").await).await;
    assert_eq!(unlink(&server, &first).await.status, 204);
    own_phone(&server, &session).await;
}

/// The routes that are for a signed-in user: a token stands for no one.
#[tokio::test]
async fn only_a_signed_in_user_has_a_phone() {
    let server = Server::start();
    let session = server.session("editor").await;
    let (id, phone) = own_phone(&server, &session).await;
    let seen = format!("{MINE}/{id}/seen");

    let mut said = String::new();
    for path in [MINE, &seen] {
        let request = || server.request(Method::POST, path).json(&json!({}));
        for (who, request) in [
            ("nobody", request()),
            ("the phone itself", request().bearer_auth(&phone)),
            (
                "the phone itself outside",
                request().bearer_auth(&phone).header(OUTSIDE.0, OUTSIDE.1),
            ),
            ("the admin token", request().bearer_auth(ADMIN_TOKEN)),
            (
                "a page without the header",
                request().header("Cookie", cookie(&session)),
            ),
        ] {
            let path = path.replace(&id, "<id>");
            said += &told(format!("{path} {who}"), &send(request).await);
        }
    }
    assert_snapshot!(said);
}

/// Through the session, which counts from anywhere. It doesn't make the phone look online.
#[tokio::test]
async fn a_phone_away_from_home_tells_its_version() {
    let server = Server::start();
    let session = server.session("viewer").await;
    let (id, token) = own_phone(&server, &session).await;
    works(&server, &token).await;
    server
        .sql("UPDATE device SET last_seen_at = '2026-11-01 08:00:00.000000'")
        .await;

    let request = server.write(Method::POST, &format!("{MINE}/{id}/seen"), &session);
    let request = request.header(OUTSIDE.0, OUTSIDE.1);
    let answer = send(request.json(&json!({"app_version": "1.4.0"}))).await;

    assert_eq!((answer.status, answer.text.as_str()), (204, ""));
    let phone = one_listed(&server, &id).await;
    assert_eq!(phone["fw_version"], "1.4.0");
    assert_eq!(phone["queue_length"], 2);
    assert_eq!(phone["online"], false);
    assert_eq!(phone["last_seen_at"], "2026-11-01T08:00:00Z");
}

/// Someone else's phone, a shared one and a revoked one are all "no such phone".
#[tokio::test]
async fn only_the_user_s_own_phone_tells_its_version() {
    let server = Server::start();
    let session = server.session("editor").await;
    let (mine, _) = own_phone(&server, &session).await;
    let (revoked, _) = own_phone(&server, &session).await;
    revoke(&server, &revoked).await;
    let (theirs, _) = own_phone(&server, &server.session("viewer").await).await;
    paired(&server, "shared").await;
    let seen = |id: &str, body: Value| {
        let path = format!("{MINE}/{id}/seen");
        send(server.write(Method::POST, &path, &session).json(&body))
    };

    for id in ["shared", &theirs, &revoked, "nobody"] {
        let answer = seen(id, json!({"app_version": "1.4.0"})).await;
        let refused = r#"{"detail":"no such phone of yours"}"#;
        assert_eq!(
            (answer.status, answer.text.as_str()),
            (404, refused),
            "{id}"
        );
    }
    let changed = "SELECT count(*) FROM device WHERE fw_version IS NOT NULL";
    assert_eq!(server.count(changed).await, 0);
    let mut said = String::new();
    for body in [
        json!({}),
        json!({"app_version": ""}),
        json!({"app_version": "x".repeat(33), "x": 1}),
    ] {
        said += &told(&body, &seen(&mine, body.clone()).await);
    }
    assert_snapshot!(said);
}
