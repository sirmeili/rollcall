//! The answers to a request that can't be done. They have the bodies the Python server gives.

use std::fmt::Display;

use axum::Json;
use axum::body::Body;
use axum::http::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, WWW_AUTHENTICATE};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Serialize, Serializer};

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
    /// The Python server hasn't started yet, or is down.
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

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        match self {
            Self::NotSignedIn => unauthorized("Not signed in or invalid token"),
            Self::WrongPassword => unauthorized("invalid username or password"),
            Self::TokenFromOutside => {
                only_on_lan("tokens are accepted only from the local network")
            }
            Self::SetUpFromOutside => only_on_lan("phones can be set up only on the home network"),
            Self::ScannerMayNot => {
                detail(StatusCode::FORBIDDEN, "scanners cannot use this endpoint")
            }
            Self::RoleNeeded(role) => {
                let needed = format!("requires the {} role", role.name());
                detail(StatusCode::FORBIDDEN, needed)
            }
            Self::OnlySignedIn => detail(
                StatusCode::FORBIDDEN,
                "only signed-in users can use this endpoint",
            ),
            Self::OnlyScanners => {
                detail(StatusCode::FORBIDDEN, "only scanners can use this endpoint")
            }
            Self::NoWriteHeader => detail(StatusCode::FORBIDDEN, "missing x-requested-with header"),
            Self::TooLarge => detail(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large"),
            Self::NotJson(character) => {
                let place = vec![Place::Name("body"), Place::Number(character)];
                let problem = Problem::new("json_invalid", place, "JSON decode error".to_owned());
                detail(StatusCode::UNPROCESSABLE_ENTITY, [problem])
            }
            Self::InForm(problems) => detail(StatusCode::UNPROCESSABLE_ENTITY, Form { problems }),
            Self::InField(field, problem) => {
                let problems = vec![(field.to_owned(), problem)];
                detail(StatusCode::UNPROCESSABLE_ENTITY, Form { problems })
            }
            Self::InSettings(problems) => {
                detail(StatusCode::UNPROCESSABLE_ENTITY, Form { problems })
            }
            Self::Refused(status, why) => detail(status, why),
            Self::RefusedWith(status, why) => detail(status, why),
            Self::NotFound(what) => detail(StatusCode::NOT_FOUND, what),
            Self::Invalid(problems) => detail(StatusCode::UNPROCESSABLE_ENTITY, problems),
            Self::Starting => starting(),
            Self::Broken(reason) => {
                eprintln!("rollcall: could not answer: {reason}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response()
            }
        }
    }
}

/// The body of every refusal: a text, or a list of problems.
#[derive(Serialize)]
struct Refusal<T> {
    detail: T,
}

#[derive(Serialize)]
struct Form<T: Serialize> {
    #[serde(serialize_with = "as_object")]
    problems: Vec<(T, T)>,
}

fn as_object<T: Serialize, S: Serializer>(
    problems: &[(T, T)],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(problems.iter().map(|(name, why)| (name, why)))
}

fn unauthorized(why: &str) -> Response {
    let mut answer = detail(StatusCode::UNAUTHORIZED, why);
    let bearer = HeaderValue::from_static("Bearer");
    answer.headers_mut().insert(WWW_AUTHENTICATE, bearer);
    answer
}

fn only_on_lan(why: &str) -> Response {
    let mut answer = detail(StatusCode::FORBIDDEN, why);
    let reason = HeaderValue::from_static("local-network-only");
    answer.headers_mut().insert(REFUSED, reason);
    answer
}

fn detail(status: StatusCode, detail: impl Serialize) -> Response {
    (status, Json(Refusal { detail })).into_response()
}

/// The answer to a method that a path doesn't have. `allowed` names those it has.
pub fn wrong_method(allowed: &'static str) -> Response {
    let mut answer = detail(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed");
    let allowed = HeaderValue::from_static(allowed);
    answer.headers_mut().insert(ALLOW, allowed);
    answer
}

/// The answer while the Python server is starting, restarting or stopped. It is a 502, as from
/// any proxy: the app reads a 503 as "no tag key constant". And it has no `X-RollCall` header,
/// which tells a paired phone that the server itself answered.
fn starting() -> Response {
    let detail = r#"{"detail":"RollCall is starting or restarting. Try again in a moment."}"#;
    let mut answer = Response::new(Body::from(detail));
    *answer.status_mut() = StatusCode::BAD_GATEWAY;
    let headers = answer.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    answer
}
