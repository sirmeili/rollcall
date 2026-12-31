//! Who may use each route of print requests (ADR-0017), and what everyone else is told.

mod support;

use insta::assert_snapshot;
use reqwest::Method;
use serde_json::{Value, json};
use support::answer::{Answer, send};
use support::callers::cookie;
use support::requests::{Desk, REQUESTS, request};
use support::server::Server;

const ADMIN_TOKEN: &str = "an-admin-token";

/// Every route, about rita's request.
const ROUTES: [(Method, &str); 17] = [
    (Method::GET, ""),
    (Method::GET, "/count"),
    (Method::POST, ""),
    (Method::GET, "/1"),
    (Method::PATCH, "/1"),
    (Method::POST, "/1/priority"),
    (Method::POST, "/1/moves"),
    (Method::POST, "/1/next-to-print"),
    (Method::PUT, "/1/job-count"),
    (Method::PUT, "/1/choices/1/grams"),
    (Method::POST, "/1/choices/1/holds"),
    (Method::PUT, "/1/holds/1"),
    (Method::DELETE, "/1/holds/1"),
    (Method::POST, "/photo-uploads"),
    (Method::POST, "/1/photos"),
    (Method::GET, A_PHOTO),
    (Method::DELETE, A_PHOTO),
];

const A_PHOTO: &str = "/1/photos/00000000-0000-4000-8000-000000000001";

enum Who {
    Session(String),
    Token(String),
    Nobody,
}

async fn as_who(server: &Server, who: &Who, method: Method, path: &str, body: &Value) -> Answer {
    let path = format!("{REQUESTS}{path}");
    let request = match who {
        Who::Session(session) => server.write(method, &path, session),
        Who::Token(token) => server.request(method, &path).bearer_auth(token),
        Who::Nobody => server.request(method, &path),
    };
    send(request.json(body)).await
}

/// The status, and the text about why not. A list of fields that aren't right only says that the
/// caller got that far.
fn short(answer: &Answer) -> String {
    let status = answer.status;
    if status < 300 {
        return status.to_string();
    }
    match &answer.json()["detail"] {
        Value::String(why) => format!("{status} {why}"),
        _ => format!("{status} (fields)"),
    }
}

async fn callers(desk: &Desk) -> Vec<(&'static str, Who)> {
    let server = &desk.shelf.server;
    vec![
        ("nobody", Who::Nobody),
        ("a Viewer", Who::Session(desk.vic.clone())),
        ("the requester", Who::Session(desk.rita.clone())),
        ("another Requester", Who::Session(desk.sam.clone())),
        ("an Editor", Who::Session(desk.editor.clone())),
        ("an Admin", Who::Session(desk.admin.clone())),
        ("a scanner", Who::Token(desk.shelf.scanner.clone())),
        (
            "a Viewer's token",
            Who::Token(server.machine_token("viewer").await),
        ),
        (
            "an Editor's token",
            Who::Token(server.machine_token("editor").await),
        ),
        (
            "an Admin's token",
            Who::Token(server.machine_token("admin").await),
        ),
        ("ADMIN_TOKEN", Who::Token(ADMIN_TOKEN.to_owned())),
    ]
}

/// The bodies are empty, so a caller who may is told of the fields: who may is checked first.
#[tokio::test]
async fn each_route_is_for_some_callers() {
    let desk = Desk::on(Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)])).await;
    desk.submitted(json!({})).await;
    let callers = callers(&desk).await;
    let mut said = String::new();
    for (method, path) in ROUTES {
        said += &format!("{method} {path}\n");
        for (name, who) in &callers {
            let answer = as_who(&desk.shelf.server, who, method.clone(), path, &json!({})).await;
            said += &format!("  {name}: {}\n", short(&answer));
        }
    }
    assert_snapshot!(said);
}

/// Another user's request reads as one that isn't there, in every route.
#[tokio::test]
async fn nobody_learns_of_a_request_they_may_not_see() {
    let desk = Desk::new().await;
    desk.submitted(json!({})).await;
    let mut said = String::new();
    for (session, id) in [
        (&desk.sam, 1),
        (&desk.sam, 99),
        (&desk.rita, 99),
        (&desk.admin, 99),
    ] {
        let seen = json!({"from_status": "submitted"});
        let all = [
            (Method::GET, "", json!({})),
            (Method::PATCH, "", request(json!({}))),
            (Method::POST, "/priority", json!({"priority": "urgent"})),
            (
                Method::POST,
                "/moves",
                json!({"from_status": "submitted", "to_status": "approved"}),
            ),
            (
                Method::POST,
                "/next-to-print",
                json!({"from_status": "submitted", "printer_id": 1}),
            ),
            (
                Method::PUT,
                "/job-count",
                json!({"from_status": "submitted", "job_count": 2}),
            ),
            (
                Method::PUT,
                "/choices/1/grams",
                json!({"from_status": "submitted", "grams": 5}),
            ),
            (Method::DELETE, "/holds/1?from_status=submitted", seen),
            (
                Method::POST,
                "/photos",
                json!({"photo_ids": ["00000000-0000-4000-8000-000000000001"]}),
            ),
            (Method::GET, &A_PHOTO[2..], json!({})),
            (Method::DELETE, &A_PHOTO[2..], json!({})),
        ];
        said += &format!("{session} {id}\n");
        for (method, path, body) in all {
            let path = format!("/{id}{path}");
            let answer = desk.ask(session, method.clone(), &path, &body).await;
            said += &format!("  {method} {path}: {}\n", short(&answer));
        }
    }
    assert_snapshot!(said);
}

/// Someone who was a Requester still sees and cancels what they asked for, but asks for nothing
/// new.
#[tokio::test]
async fn a_former_requester_keeps_their_requests() {
    let desk = Desk::new().await;
    let id = desk.submitted(json!({})).await;
    desk.sql("UPDATE user SET requester = 0 WHERE username = 'rita'")
        .await;
    let rita = &desk.rita;
    let body = request(json!({"title": "Another"}));

    let listed = desk.get(rita, "").await;
    let submitted = desk.ask(rita, Method::POST, "", &body).await;
    let edited = desk.ask(rita, Method::PATCH, "/1", &body).await;
    let cancelled = desk
        .moving(rita, id, "submitted", "cancelled", json!({}))
        .await;

    assert_eq!(listed.json().as_array().unwrap().len(), 1);
    assert_eq!(
        short(&submitted),
        "403 You can no longer submit or edit print requests."
    );
    assert_eq!(short(&edited), short(&submitted));
    assert_eq!(short(&cancelled), "200");
}

/// What each may do is also in the answer, for the page to show.
#[tokio::test]
async fn the_answer_says_what_the_caller_may_do() {
    let desk = Desk::on(Server::start_with(&[("ADMIN_TOKEN", ADMIN_TOKEN)])).await;
    let id = desk.submitted(json!({})).await;
    let mut callers = callers(&desk).await;
    callers.retain(|(name, _)| {
        ![
            "nobody",
            "a Viewer",
            "another Requester",
            "a scanner",
            "a Viewer's token",
        ]
        .contains(name)
    });
    // An Editor's own.
    desk.sql("UPDATE user SET requester = 1 WHERE username = 'editor'")
        .await;
    desk.submitted_by(&desk.editor, json!({})).await;

    let mut said = String::new();
    for status in support::requests::STATUSES {
        desk.put_in(id, status).await;
        desk.put_in(2, status).await;
        said += &format!("{status}\n");
        for (name, who) in &callers {
            let get = as_who(&desk.shelf.server, who, Method::GET, "/1", &json!({})).await;
            said += &format!("  {name}: {}\n", may(&get.json()));
        }
        let own = desk.seen(&desk.editor, 2).await;
        said += &format!("  an Editor, of their own: {}\n", may(&own));
    }
    assert_snapshot!(said);
}

/// The `can_…` fields that are true, and the moves, with whether each needs a reason or takes
/// photos.
fn may(request: &Value) -> String {
    let fields = request.as_object().unwrap();
    let can = fields
        .iter()
        .filter(|(name, value)| name.starts_with("can_") && value.as_bool().unwrap())
        .map(|(name, _)| name.trim_start_matches("can_").to_owned());
    let moves = request["moves"].as_array().unwrap().iter().map(|one| {
        let to = one["to_status"].as_str().unwrap();
        let reason = if one["reason_required"] == true {
            "!"
        } else {
            ""
        };
        let photos = if one["photos"] == true { "+photos" } else { "" };
        format!("->{to}{reason}{photos}")
    });
    can.chain(moves).collect::<Vec<_>>().join(" ")
}

/// Bodies aren't read for someone who may not, but the header against other sites is checked.
#[tokio::test]
async fn a_write_needs_the_web_apps_header() {
    let desk = Desk::new().await;
    let server = &desk.shelf.server;
    for (method, path) in ROUTES
        .into_iter()
        .filter(|(method, _)| method != Method::GET)
    {
        let request = server.request(method, &format!("{REQUESTS}{path}"));
        let answer = send(request.header("Cookie", cookie(&desk.admin))).await;
        assert_eq!(short(&answer), "403 missing x-requested-with header");
    }
}
