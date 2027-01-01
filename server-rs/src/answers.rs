//! The answers to a request that can't be done. They have the bodies the Python server gives.

use std::fmt::Display;

use axum::Json;
use axum::http::header::{ALLOW, CACHE_CONTROL, WWW_AUTHENTICATE};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use crate::callers::Role;
use crate::query::{Place, Problem};

/// Tells the phone app that it is away from home, so it keeps its scans for later.
const REFUSED: HeaderName = HeaderName::from_static("x-rollcall-refused");

/// Why a request isn't done. A handler returns it with `?`, and it becomes the answer.
#[derive(Debug)]
pub enum Failure {
    NotSignedIn,
    TokenFromOutside,
    ScannerMayNot,
    /// The caller's role doesn't allow what this one does.
    RoleNeeded(Role),
    /// The caller is a token, which acts for no user.
    OnlySignedIn,
    /// The caller isn't a scanner.
    OnlyScanners,
    /// The caller isn't a machine token.
    OnlyMachineTokens,
    /// A phone is set up only on the LAN.
    SetUpFromOutside,
    /// Without the header that the web app sends with every write.
    NoWriteHeader,
    WrongPassword,
    TooLarge,
    /// There is no such thing, or nothing at this path. The text says what.
    NotFound(&'static str),
    /// The body isn't JSON from this character on.
    NotJson(usize),
    /// What is wrong with the values in the URL or the body's fields.
    Invalid(Vec<Problem>),
    /// What is wrong with fields of a form that shows a text beside each: their names, and a
    /// sentence.
    InForm(Vec<(&'static str, &'static str)>),
    /// The same for one field, with something in the text that isn't always the same.
    InField(&'static str, String),
    /// The same for settings, with the names that the client sent.
    InSettings(Vec<(String, String)>),
    /// Anything that only one route says.
    Refused(StatusCode, &'static str),
    /// The same, with something in the text that isn't always the same, such as a name.
    RefusedWith(StatusCode, String),
    /// There is no MCP tool with this name.
    ToolNotFound(String),
    /// The Python server hasn't started yet, or is down. It is a 502, as from any proxy: the app
    /// reads a 503 as "no tag key constant". And it has no `X-RollCall` header, which tells a
    /// paired phone that the server itself answered.
    Starting,
    /// Something went wrong here. The reason is logged, and not shown to the client.
    Broken(String),
}

impl From<sqlx::Error> for Failure {
    fn from(error: sqlx::Error) -> Self {
        Self::broken("the database", error)
    }
}

impl From<getrandom::Error> for Failure {
    fn from(error: getrandom::Error) -> Self {
        Self::broken("random bytes", error)
    }
}

impl Failure {
    pub fn broken(what: &str, error: impl Display) -> Self {
        Self::Broken(format!("{what}: {error}"))
    }
}

impl Failure {
    /// The status, and what the client is told: a text, or what is wrong with each value. None if
    /// something went wrong here: the reason is logged.
    pub fn told(self) -> Option<(StatusCode, Value)> {
        let invalid = StatusCode::UNPROCESSABLE_ENTITY;
        let (status, why) = match self {
            Self::NotSignedIn => (
                StatusCode::UNAUTHORIZED,
                "Not signed in or invalid token".into(),
            ),
            Self::WrongPassword => (
                StatusCode::UNAUTHORIZED,
                "invalid username or password".into(),
            ),
            Self::TokenFromOutside => forbidden("tokens are accepted only from the local network"),
            Self::SetUpFromOutside => forbidden("phones can be set up only on the home network"),
            Self::ScannerMayNot => forbidden("scanners cannot use this endpoint"),
            Self::RoleNeeded(role) => {
                let needed = format!("requires the {} role", role.name());
                (StatusCode::FORBIDDEN, needed.into())
            }
            Self::OnlySignedIn => forbidden("only signed-in users can use this endpoint"),
            Self::OnlyScanners => forbidden("only scanners can use this endpoint"),
            Self::OnlyMachineTokens => forbidden("only machine tokens can use this endpoint"),
            Self::NoWriteHeader => forbidden("missing x-requested-with header"),
            Self::TooLarge => (
                StatusCode::PAYLOAD_TOO_LARGE,
                "Request body too large".into(),
            ),
            Self::NotJson(character) => {
                let place = vec![Place::Name("body"), Place::Number(character)];
                let problem = Problem::new("json_invalid", place, "JSON decode error".to_owned());
                (invalid, json!([problem]))
            }
            Self::InForm(problems) => (invalid, in_form(problems)),
            Self::InField(field, problem) => (invalid, in_form([(field, problem)])),
            Self::InSettings(problems) => (invalid, in_form(problems)),
            Self::Invalid(problems) => (invalid, json!(problems)),
            Self::Refused(status, why) => (status, why.into()),
            Self::RefusedWith(status, why) => (status, why.into()),
            Self::NotFound(what) => (StatusCode::NOT_FOUND, what.into()),
            Self::ToolNotFound(name) => (
                StatusCode::NOT_FOUND,
                format!("no tool named {name}").into(),
            ),
            Self::Starting => (
                StatusCode::BAD_GATEWAY,
                "RollCall is starting or restarting. Try again in a moment.".into(),
            ),
            Self::Broken(reason) => {
                eprintln!("rollcall: could not answer: {reason}");
                return None;
            }
        };
        Some((status, why))
    }

    /// A header that the answer needs.
    fn header(&self) -> Option<(HeaderName, &'static str)> {
        match self {
            Self::NotSignedIn | Self::WrongPassword => Some((WWW_AUTHENTICATE, "Bearer")),
            Self::TokenFromOutside | Self::SetUpFromOutside => {
                Some((REFUSED, "local-network-only"))
            }
            Self::Starting => Some((CACHE_CONTROL, "no-store")),
            _ => None,
        }
    }
}

fn forbidden(why: &str) -> (StatusCode, Value) {
    (StatusCode::FORBIDDEN, why.into())
}

/// For a form that shows a text beside each field.
fn in_form<N: Into<String>, W: Into<Value>>(problems: impl IntoIterator<Item = (N, W)>) -> Value {
    let problems = problems.into_iter();
    let problems: Map<String, Value> = problems
        .map(|(name, why)| (name.into(), why.into()))
        .collect();
    json!({ "problems": problems })
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let header = self.header();
        let Some((status, why)) = self.told() else {
            return (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response();
        };
        let mut answer = detail(status, why);
        if let Some((name, value)) = header {
            let value = HeaderValue::from_static(value);
            answer.headers_mut().insert(name, value);
        }
        answer
    }
}

fn detail(status: StatusCode, why: Value) -> Response {
    (status, Json(json!({ "detail": why }))).into_response()
}

/// The answer to a method that a path doesn't have. `allowed` names those it has.
pub fn wrong_method(allowed: &'static str) -> Response {
    let mut answer = detail(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed".into());
    let allowed = HeaderValue::from_static(allowed);
    answer.headers_mut().insert(ALLOW, allowed);
    answer
}
