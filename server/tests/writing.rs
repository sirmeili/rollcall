//! What every route that changes something shares: who may write, the `X-Requested-With` header
//! (ADR-0026), and how a body is read and checked. Users and machine tokens stand for the rest.

mod support;

use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};

use http_body_util::Full;
use hyper::body::{Body as HttpBody, Bytes, Frame};
use insta::assert_snapshot;
use reqwest::header::CONTENT_TYPE;
use reqwest::{Body, Method, RequestBuilder};
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::{PASSWORD, cookie, time_from_now};
use support::fake_catalog::FakeCatalog;
use support::server::Server;

const USERS: &str = "/api/v1/users";
const TOKENS: &str = "/api/v1/tokens";
const ACCOUNT: &str = "/api/v1/auth/me";
const ADMIN_TOKEN: &str = "an-admin-token";

/// Every route that is for Admins only.
const FOR_ADMINS: [(Method, &str); 27] = [
    (Method::GET, USERS),
    (Method::POST, USERS),
    (Method::PATCH, "/api/v1/users/99"),
    (Method::GET, TOKENS),
    (Method::POST, TOKENS),
    (Method::DELETE, "/api/v1/tokens/99"),
    (Method::GET, "/api/v1/settings/email"),
    (Method::PUT, "/api/v1/settings/email"),
    (Method::DELETE, "/api/v1/settings/email/smtp_host"),
    (Method::GET, "/api/v1/settings/email/status"),
    (Method::GET, "/api/v1/devices"),
    (Method::POST, "/api/v1/devices"),
    (Method::DELETE, "/api/v1/devices/nobody"),
    (Method::POST, "/api/v1/devices/nobody/revoke"),
    (Method::POST, "/api/v1/devices/nobody/rotate"),
    (Method::GET, "/api/v1/catalog/sync"),
    (Method::POST, "/api/v1/catalog/sync"),
    (Method::GET, "/api/v1/settings/home-assistant"),
    (Method::PUT, "/api/v1/settings/home-assistant"),
    (Method::DELETE, "/api/v1/settings/home-assistant/ha_url"),
    (Method::POST, "/api/v1/settings/home-assistant/test"),
    (Method::GET, "/api/v1/printers"),
    (Method::POST, "/api/v1/printers"),
    (Method::PATCH, "/api/v1/printers/99"),
    (Method::DELETE, "/api/v1/printers/99"),
    (Method::POST, "/api/v1/printers/99/test"),
    (Method::POST, "/api/v1/printers/99/unpin"),
];

/// Every route that is for Editors and up. Undoing an event is too, but scanners may do it.
const FOR_EDITORS: [(Method, &str); 28] = [
    (Method::POST, "/api/v1/products"),
    (Method::PATCH, "/api/v1/products/99"),
    (Method::POST, "/api/v1/spools"),
    (Method::PATCH, "/api/v1/spools"),
    (Method::PATCH, "/api/v1/spools/99"),
    (Method::POST, "/api/v1/spools/99/events"),
    (Method::POST, "/api/v1/review/events/x/accept"),
    (Method::POST, "/api/v1/review/events/x/accept-as-new"),
    (Method::POST, "/api/v1/review/events/x/unaccept"),
    (Method::POST, "/api/v1/review/tags/x/dismiss"),
    (Method::POST, "/api/v1/review/tags/x/restore"),
    (Method::POST, "/api/v1/review/spools/99/dismiss"),
    (Method::POST, "/api/v1/review/spools/99/restore"),
    (Method::POST, "/api/v1/review/duplicates/99/same-product"),
    (Method::POST, "/api/v1/review/duplicates/99/keep-separate"),
    (Method::POST, "/api/v1/review/duplicates/99/restore"),
    (Method::POST, "/api/v1/review/duplicates/x/restore"),
    (Method::POST, "/api/v1/shopping-list/hand-reasons"),
    (Method::DELETE, "/api/v1/shopping-list/hand-reasons/99"),
    (Method::POST, "/api/v1/shopping-list/items/99/ordered"),
    (Method::PUT, "/api/v1/shopping-list/items/99/on-order"),
    (Method::PUT, "/api/v1/shopping-list/items/99/size"),
    (Method::POST, "/api/v1/shopping-list/items/99/dismiss"),
    (Method::POST, "/api/v1/shopping-list/items/99/bring-back"),
    (Method::POST, "/api/v1/shopping-list/suggestions/99/add"),
    (Method::POST, "/api/v1/shopping-list/suggestions/99/dismiss"),
    (Method::GET, "/api/v1/printers/current-jobs"),
    (Method::GET, "/api/v1/printers/status"),
];

fn with_admin_token() -> Server {
    Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)])
}

/// A request to make a machine token, without a body.
fn make_token(server: &Server) -> RequestBuilder {
    let request = server.request(Method::POST, TOKENS);
    request.bearer_auth(ADMIN_TOKEN)
}

/// What is wrong with the body, on one line for each problem: where, the type and the message.
fn problems(answer: &Answer) -> String {
    assert_eq!(answer.status, 422, "{}", answer.text);
    let detail = answer.json()["detail"].clone();
    let lines: Vec<String> = detail
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            // Never what was sent.
            assert_eq!(problem.as_object().unwrap().len(), 3);
            format!("{} {} {}", problem["loc"], problem["type"], problem["msg"])
        })
        .collect();
    lines.join("\n")
}

// --- Who may write -----------------------------------------------------------------------------

#[tokio::test]
async fn a_route_refuses_everyone_whose_role_is_too_low() {
    // What an Admin's sync downloads.
    let catalog = FakeCatalog::start();
    let settings = [&catalog.settings()[..], &[("ADMIN_TOKEN", ADMIN_TOKEN)]].concat();
    let server = Server::start_with(&settings);
    server.store_device_token("rcd_phone").await;
    let mut callers = Vec::new();
    for role in ["viewer", "editor", "admin"] {
        callers.push((
            role,
            server.session(role).await,
            server.machine_token(role).await,
        ));
    }
    // Requester is no role (ADR-0017).
    server
        .sql("UPDATE user SET requester = 1 WHERE username = 'viewer'")
        .await;

    let for_admins = FOR_ADMINS.map(|route| (route, "admin", vec!["admin"]));
    let for_editors = FOR_EDITORS.map(|route| (route, "editor", vec!["editor", "admin"]));
    for ((method, path), needed, enough) in for_admins.into_iter().chain(for_editors) {
        let request = || server.request(method.clone(), path).json(&json!({}));
        let what = format!("{method} {path}");
        for (role, session, token) in &callers {
            let session = request().header("Cookie", cookie(session));
            let session = send(session.header("X-Requested-With", "rollcall")).await;
            let token = send(request().bearer_auth(token)).await;
            assert_eq!(session.status, token.status, "{what} {role}");
            if enough.contains(role) {
                assert!(![401, 403].contains(&token.status), "{what}");
            } else {
                assert_eq!(token.status, 403, "{what} {role}");
                let detail = format!(r#"{{"detail":"requires the {needed} role"}}"#);
                assert_eq!((&session.text, &token.text), (&detail, &detail));
            }
        }
        let scanner = send(request().bearer_auth("rcd_phone")).await;
        assert_eq!(scanner.status, 403, "{what}");
        let detail = r#"{"detail":"scanners cannot use this endpoint"}"#;
        assert_eq!(scanner.text, detail);
        let admin = send(request().bearer_auth(ADMIN_TOKEN)).await;
        assert!(![401, 403].contains(&admin.status), "{what}");
        for nobody in [request(), request().bearer_auth("rcm_unknown")] {
            let nobody = send(nobody).await;
            assert_eq!(nobody.status, 401, "{what}");
            assert_eq!(nobody.header("www-authenticate"), Some("Bearer"));
        }
        let outside = request().header("X-Forwarded-For", "203.0.113.7");
        let outside = send(outside.bearer_auth(ADMIN_TOKEN)).await;
        assert_eq!(outside.status, 403, "{what}");
        assert_eq!(
            outside.header("x-rollcall-refused"),
            Some("local-network-only")
        );
    }
}

/// A page on another site can make a signed-in browser send a request, but can't add the header.
#[tokio::test]
async fn a_session_s_write_needs_the_header() {
    let server = with_admin_token();
    let session = server.session("admin").await;
    let writes = |value: Option<&'static str>, body: Value| {
        let request = server.request(Method::POST, USERS).json(&body);
        let request = request.header("Cookie", cookie(&session));
        send(match value {
            Some(value) => request.header("X-Requested-With", value),
            None => request,
        })
    };

    for value in [
        None,
        Some(""),
        Some("XMLHttpRequest"),
        Some("RollCall"),
        Some("rollcall, rollcall"),
    ] {
        // Said before anything about the body.
        let answer = writes(value, json!({})).await;
        assert_eq!(answer.status, 403, "{value:?}");
        let detail = r#"{"detail":"missing x-requested-with header"}"#;
        assert_eq!(answer.text, detail);
    }
    // The second is what the app sent before the rename.
    for value in ["rollcall", "filament-tracker"] {
        let body = json!({"username": value, "password": PASSWORD, "role": "viewer"});
        assert_eq!(writes(Some(value), body).await.status, 201, "{value}");
    }
    // Reading doesn't need it, nor does a token, which no page has.
    let read = server.get(USERS).header("Cookie", cookie(&session));
    assert_eq!(send(read).await.status, 200);
    let token = server.request(Method::POST, USERS).bearer_auth(ADMIN_TOKEN);
    assert_eq!(send(token.json(&json!({}))).await.status, 422);
    // Without a session, there is nothing to protect.
    let nobody = server.request(Method::POST, USERS).json(&json!({}));
    assert_eq!(send(nobody).await.status, 401);
}

/// A session is renewed by a write that is refused for the role, but not by one without the
/// header.
#[tokio::test]
async fn a_write_renews_the_session() {
    let server = Server::start();
    let session = server.session("viewer").await;
    let end = time_from_now("+1 days");
    server
        .sql(&format!("UPDATE session SET expires_at = {end}"))
        .await;

    let bare = server.request(Method::POST, USERS).json(&json!({}));
    let bare = send(bare.header("Cookie", cookie(&session))).await;
    let refused = send(server.write(Method::POST, USERS, &session).json(&json!({}))).await;

    assert_eq!((bare.status, bare.header("set-cookie")), (403, None));
    assert_eq!(refused.text, r#"{"detail":"requires the admin role"}"#);
    let renewed = refused.header("set-cookie").unwrap();
    assert!(
        renewed.starts_with(&format!("rc_session={session};")),
        "{renewed}"
    );
}

// --- Reading a body ----------------------------------------------------------------------------

/// What is wrong with a body that isn't JSON, and where.
#[tokio::test]
async fn a_body_must_be_json() {
    let server = with_admin_token();
    let mut said = String::new();
    for body in [
        " ",
        "{",
        "{ ",
        r#"{"a""#,
        r#"{"a" 1}"#,
        r#"{"a":"#,
        r#"{"a": "#,
        r#"{"a":1"#,
        r#"{"a":1 "#,
        r#"{"a":1,"#,
        r#"{"a":1, "#,
        r#"{"a":1,}"#,
        "{a:1}",
        r#"{"a":1}x"#,
        "{\"a\":1}\n\n x",
        "[",
        "[ ",
        "[1,",
        "[1, ",
        "[1,]",
        "[1 2]",
        "[1",
        "[1 ",
        r#"{"a":[}"#,
        r#"{"a":tru}"#,
        "nul",
        "None",
        "-",
        "01",
        "-01",
        "1.",
        "1e",
        "1e+",
        ".5",
        "+1",
        "Inf",
        "\"abc",
        "\"",
        "\"\\",
        "\"\\u",
        "\"\\x\"",
        r#""\u12""#,
        r#""\u12G4""#,
        r#""\ud83d\u12""#,
        "\"a\tb\"",
        "'a'",
        "\u{b}{}",
        "{é",
        "{\"é\":\"🔑\"",
        "\u{feff}{",
    ] {
        let request = make_token(&server).header(CONTENT_TYPE, "application/json");
        let answer = send(request.body(body)).await;
        said += &format!("{body:?}: {}\n", problems(&answer));
    }
    assert_snapshot!(said);
}

/// JSON that isn't an object.
#[tokio::test]
async fn a_body_must_be_an_object() {
    let server = with_admin_token();
    for body in [
        "null",
        "true",
        "[]",
        "3",
        "-1.5e+3",
        "\"x\"",
        r#""\ud800""#,
        "NaN",
        "-Infinity",
        "[[{}]]",
        " [1 , {\"a\" : null}] \r\n",
    ] {
        let request = make_token(&server).header(CONTENT_TYPE, "application/json");
        let answer = send(request.body(body)).await;
        let problem = "[\"body\"] \"model_attributes_type\" \"Input should be a valid dictionary \
                       or object to extract fields from\"";
        assert_eq!(problems(&answer), problem, "{body}");
    }
    let nothing = make_token(&server).header(CONTENT_TYPE, "application/json");
    let nothing = send(nothing).await;
    assert_eq!(problems(&nothing), r#"["body"] "missing" "Field required""#);
}

/// The type decides whether a body is read as JSON, so a form on another site can't send one.
#[tokio::test]
async fn a_body_must_say_that_it_is_json() {
    let server = with_admin_token();
    let body = r#" {"name": "H\u0041 \ud83d\udd11", "role": "viewer"} "#;

    for (content_type, status) in [
        ("application/json", 201),
        ("APPLICATION/JSON; charset=x", 201),
        ("application/vnd.a+json", 201),
        ("application/+json", 201),
        (" application/json ;", 201),
        ("", 422),
        ("text/plain", 422),
        ("text/json", 422),
        ("application/x-www-form-urlencoded", 422),
        ("application/jsonx", 422),
        ("application/json, text/plain", 422),
        ("application/json/x", 422),
        ("json", 422),
    ] {
        let request = make_token(&server).header(CONTENT_TYPE, content_type);
        let answer = send(request.body(body)).await;
        assert_eq!(answer.status, status, "{content_type:?}: {}", answer.text);
        if status == 201 {
            assert_eq!(answer.json()["name"], "HA 🔑");
        }
    }
    let answer = send(make_token(&server).body(body)).await;
    assert!(problems(&answer).contains("model_attributes_type"));
}

#[tokio::test]
async fn a_body_that_is_not_text_is_refused() {
    let server = with_admin_token();
    let request = make_token(&server).header(CONTENT_TYPE, "application/json");

    let answer = send(request.body(b"{\"name\": \"\xff\"}".to_vec())).await;

    assert_eq!(answer.status, 400);
    assert_eq!(
        answer.text,
        r#"{"detail":"There was an error parsing the body"}"#
    );
}

/// Before the caller is looked at, unlike what is wrong with a field.
#[tokio::test]
async fn a_broken_body_is_refused_first() {
    let server = Server::start();
    let nobody = |body: &'static str| {
        let request = server.request(Method::POST, TOKENS);
        send(request.header(CONTENT_TYPE, "application/json").body(body))
    };

    assert_eq!(nobody("{").await.status, 422);
    assert_eq!(nobody("{}").await.status, 401);
}

/// A body that is sent without its length.
struct Undeclared(Full<Bytes>);

impl HttpBody for Undeclared {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Pin::new(&mut self.0).poll_frame(context)
    }
}

#[tokio::test]
async fn a_large_body_is_refused() {
    let server = with_admin_token();
    let body = |length: usize| {
        let body = r#"{"name": "HA", "role": "viewer"}"#;
        format!("{body}{}", " ".repeat(length - body.len()))
    };
    let request = || make_token(&server).header(CONTENT_TYPE, "application/json");
    // Without a declared length: it is counted as it arrives.
    let streamed = |length: usize| request().body(Body::wrap(Undeclared(Full::from(body(length)))));

    assert_eq!(send(request().body(body(16 * 1024))).await.status, 201);
    assert_eq!(send(streamed(16 * 1024)).await.status, 201);
    let declared = send(request().body(body(16 * 1024 + 1))).await;
    assert_snapshot!(declared.summary());
    let counted = send(streamed(16 * 1024 + 1)).await;
    assert_eq!(counted.summary(), declared.summary());
}

// --- Checking the fields -----------------------------------------------------------------------

/// Every problem at once: first the fields in the server's order, then the unknown ones in the
/// order they were sent.
#[tokio::test]
async fn every_problem_with_the_fields_is_told() {
    let server = with_admin_token();
    let long = "x".repeat(257);
    let mut said = String::new();
    for (method, path, bodies) in [
        (
            Method::POST,
            TOKENS,
            vec![
                json!({}),
                json!({"z": 1, "role": "VIEWER", "a": {"b": []}}),
                json!({"name": null, "role": null}),
                json!({"name": 1, "role": 2}),
                json!({"name": ["a"], "role": ["viewer"]}),
                json!({"name": "", "role": ""}),
                json!({"name": " \t ", "role": "viewer"}),
                json!({"name": format!(" {} ", &long[..101]), "role": "viewer"}),
            ],
        ),
        (
            Method::POST,
            USERS,
            vec![
                json!({"username": "", "password": "", "role": "owner", "requester": "maybe"}),
                json!({"username": &long[..65], "password": long, "role": "admin"}),
                json!({"requester": null}),
            ],
        ),
        (
            Method::PATCH,
            "/api/v1/users/one",
            vec![
                json!({"nobody": 1}),
                json!({"role": 1, "requester": 2, "disabled": [], "password": "", "email": 3}),
                json!({"email": "x".repeat(1025)}),
            ],
        ),
        (
            Method::POST,
            "/api/v1/auth/login",
            vec![json!({"username": {}, "pass": "word"})],
        ),
        (
            Method::POST,
            "/api/v1/setup",
            vec![
                json!({"code": "", "time_zone": "x".repeat(513), "kdf_salt": 1, "role": "admin"}),
                json!({"code": "x".repeat(65), "username": "a", "password": "b", "kdf_salt": null}),
            ],
        ),
    ] {
        for body in bodies {
            let request = server.request(method.clone(), path).json(&body);
            let answer = send(request.bearer_auth(ADMIN_TOKEN)).await;
            let mut sent = body.to_string();
            if sent.len() > 200 {
                sent = "(long)".to_owned();
            }
            said += &format!("{method} {path} {sent}\n{}\n\n", problems(&answer));
        }
    }
    assert_snapshot!(said);
}

/// The same for the objects in a list.
#[tokio::test]
async fn every_problem_in_a_list_is_told() {
    let server = Server::start();
    let session = server.session("admin").await;
    let good = json!({"kind": "low_stock", "channel": "email", "on": true});
    let mut said = String::new();
    for list in [
        json!(null),
        json!({}),
        json!("x"),
        json!([1, good, null, []]),
        json!([{}, good, {"kind": "everything", "channel": "pigeon", "on": "z", "q": 1}]),
        json!([{"kind": 1, "channel": null, "on": null}]),
        json!(vec![good.clone(); 65]),
        json!(vec!["x"; 70]),
    ] {
        let request = server.write(Method::PATCH, ACCOUNT, &session);
        let answer = send(request.json(&json!({"notifications": list}))).await;
        said += &format!("{}\n\n", problems(&answer));
    }
    assert_snapshot!(said);

    let request = server.write(Method::PATCH, ACCOUNT, &session);
    let most = json!({"notifications": vec![good; 64]});
    assert_eq!(send(request.json(&most)).await.status, 200);
}

/// A text that can't be written as UTF-8. The same name twice: the last value counts.
#[tokio::test]
async fn a_field_s_text_and_the_last_of_two_values_count() {
    let server = with_admin_token();
    let make = |body: &'static str| {
        let request = make_token(&server).header(CONTENT_TYPE, "application/json");
        send(request.body(body))
    };

    let half = make(r#"{"name": "a\ud800", "role": "viewer"}"#).await;
    let message = "Input should be a valid string, unable to parse raw data as a unicode string";
    assert_eq!(
        problems(&half),
        format!(r#"["body","name"] "string_unicode" "{message}""#)
    );
    let twice = make(r#"{"name": 1, "role": "viewer", "name": "b\/\"\\\b\f\n\r\tc"}"#).await;
    assert_eq!(twice.json()["name"], "b/\"\\\u{8}\u{c}\n\r\tc");
}

/// Yes and no can be written in several ways.
#[tokio::test]
async fn a_yes_or_no_can_be_written_in_several_ways() {
    let server = with_admin_token();
    let bob = server.user("bob", "viewer").await;
    let path = format!("{USERS}/{bob}");
    let set = |value: &str| {
        let body = format!(r#"{{"requester": {value}}}"#);
        let request = server.request(Method::PATCH, &path);
        let request = request.header(CONTENT_TYPE, "application/json").body(body);
        send(request.bearer_auth(ADMIN_TOKEN))
    };

    for (yes, no) in [
        ("true", "false"),
        ("1", "0"),
        ("1.0", "0.0"),
        ("1e0", "-0.0"),
        (r#""true""#, r#""False""#),
        (r#""YES""#, r#""no""#),
        (r#""on""#, r#""off""#),
        (r#""t""#, r#""f""#),
        (r#""y""#, r#""N""#),
        (r#""1""#, r#""0""#),
    ] {
        assert_eq!(set(yes).await.json()["requester"], true, "{yes}");
        assert_eq!(set(no).await.json()["requester"], false, "{no}");
    }
    let mut said = String::new();
    for neither in [
        r#"" true""#,
        r#""""#,
        r#""x""#,
        "2",
        "-1",
        "10",
        "2.0",
        "0.5",
        "NaN",
        "[]",
        "{}",
    ] {
        said += &format!("{neither}: {}\n", problems(&set(neither).await));
    }
    assert_snapshot!(said);
}

/// A number in the path, in each way that Pydantic reads one.
#[tokio::test]
async fn the_number_in_a_path_can_be_written_in_several_ways() {
    let server = with_admin_token();
    let bob = server.user("bob", "viewer").await;
    assert_eq!(bob, 1);

    for (path, status) in [
        ("1", 200),
        ("%201", 200),
        ("%2B1", 200),
        ("0_1", 200),
        ("1.0", 200),
        ("-1", 404),
        ("1.5", 422),
        ("one", 422),
        ("%FF", 422),
        ("%D9%A1", 422),
    ] {
        let request = server.request(Method::PATCH, &format!("{USERS}/{path}"));
        let answer = send(request.bearer_auth(ADMIN_TOKEN).json(&json!({}))).await;
        assert_eq!(answer.status, status, "{path}: {}", answer.text);
    }
}

// --- Other methods and paths -------------------------------------------------------------------

/// The web app's pages answer GET on any path, so a path that only takes a write is "not found"
/// for GET. Any other method is told the first one the path takes.
#[tokio::test]
async fn another_method_is_refused() {
    let server = with_admin_token();
    let methods = [
        Method::GET,
        Method::HEAD,
        Method::POST,
        Method::PUT,
        Method::PATCH,
        Method::DELETE,
        Method::OPTIONS,
    ];
    let mut said = String::new();
    for (path, taken) in [
        ("/api/v1/auth/login", "POST"),
        ("/api/v1/auth/logout", "POST"),
        (ACCOUNT, "GET PATCH"),
        ("/api/v1/auth/password", "POST"),
        ("/api/v1/setup", "GET POST"),
        (USERS, "GET POST"),
        ("/api/v1/users/1", "PATCH"),
        (TOKENS, "GET POST"),
        ("/api/v1/tokens/1", "DELETE"),
        ("/api/v1/settings/email", "GET PUT"),
        ("/api/v1/settings/email/smtp_host", "DELETE"),
        ("/api/v1/settings/email/status", "GET DELETE"),
        ("/api/v1/settings/email/test", "POST DELETE"),
        ("/api/v1/devices", "GET POST"),
        ("/api/v1/devices/heartbeat", "POST DELETE"),
        ("/api/v1/devices/unlink", "POST DELETE"),
        ("/api/v1/devices/provisioning", "GET DELETE"),
        ("/api/v1/devices/mine", "POST DELETE"),
        ("/api/v1/devices/mine/phone-1/seen", "POST"),
        ("/api/v1/devices/scanner-1", "DELETE"),
        ("/api/v1/devices/scanner-1/revoke", "POST"),
        ("/api/v1/devices/scanner-1/rotate", "POST"),
        ("/api/v1/push/config", "GET"),
        ("/api/v1/push/devices/phone-1", "PUT DELETE"),
        ("/api/v1/push/devices/phone-1/test", "POST"),
        ("/api/v1/scans", "POST"),
        ("/api/v1/events/x/revert", "POST"),
        ("/api/v1/products", "GET POST"),
        ("/api/v1/products/1", "GET PATCH"),
        ("/api/v1/spools", "GET POST PATCH"),
        ("/api/v1/spools/1", "GET PATCH"),
        ("/api/v1/spools/1/events", "POST"),
        ("/api/v1/review/events/x/accept", "POST"),
        ("/api/v1/review/events/x/accept-as-new", "POST"),
        ("/api/v1/review/events/x/unaccept", "POST"),
        ("/api/v1/review/tags/x/dismiss", "POST"),
        ("/api/v1/review/tags/x/restore", "POST"),
        ("/api/v1/review/spools/1/dismiss", "POST"),
        ("/api/v1/review/spools/1/restore", "POST"),
        ("/api/v1/review/duplicates/1/same-product", "POST"),
        ("/api/v1/review/duplicates/1/keep-separate", "POST"),
        ("/api/v1/review/duplicates/1/restore", "POST"),
        ("/api/v1/catalog", "GET"),
        ("/api/v1/catalog/sync", "GET POST"),
        ("/api/v1/shopping-list", "GET"),
        ("/api/v1/shopping-list/hand-reasons", "POST"),
        ("/api/v1/shopping-list/hand-reasons/1", "DELETE"),
        ("/api/v1/shopping-list/items/1/ordered", "POST"),
        ("/api/v1/shopping-list/items/1/on-order", "PUT"),
        ("/api/v1/shopping-list/items/1/size", "PUT"),
        ("/api/v1/shopping-list/items/1/dismiss", "POST"),
        ("/api/v1/shopping-list/items/1/bring-back", "POST"),
        ("/api/v1/shopping-list/suggestions", "POST"),
        ("/api/v1/shopping-list/suggestions/1/add", "POST"),
        ("/api/v1/shopping-list/suggestions/1/dismiss", "POST"),
    ] {
        for method in &methods {
            if taken.split(' ').any(|taken| taken == method.as_str()) {
                continue;
            }
            let answer = send(server.request(method.clone(), path)).await;
            let allow = answer.header("allow").unwrap_or("-");
            said += &format!(
                "{method} {path}: {} {allow} {}\n",
                answer.status, answer.text
            );
        }
    }
    assert_snapshot!(said);
}

#[tokio::test]
async fn a_path_with_a_slash_at_the_end_is_another_path() {
    let server = with_admin_token();
    let request = |method: Method, path: &str| {
        let request = server.request(method, path).bearer_auth(ADMIN_TOKEN);
        send(request.json(&json!({})))
    };

    for path in ["/api/v1/users/", "/api/v1/tokens/", "/api/v1/setup/"] {
        assert_eq!(request(Method::GET, path).await.status, 404, "{path}");
        assert_eq!(request(Method::POST, path).await.status, 405, "{path}");
    }
}
