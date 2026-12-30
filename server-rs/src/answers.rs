//! The answers to a request that can't be done. They have the bodies the Python server gives.

use std::fmt::Display;

use axum::Json;
use axum::body::Body;
use axum::http::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, WWW_AUTHENTICATE};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode};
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
    /// Without the header that the web app sends with every write.
    NoWriteHeader,
    WrongPassword,
    TooLarge,
    /// The body isn't JSON from this character on.
    NotJson(usize),
    /// What is wrong with the query's values or the body's fields.
    Invalid(Vec<Problem>),
    /// What is wrong with fields of a form that shows a text beside each: their names, and a
    /// sentence.
    InForm(Vec<(&'static str, &'static str)>),
    /// Anything that only one route says.
    Refused(StatusCode, &'static str),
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
                let mut answer = detail(
                    StatusCode::FORBIDDEN,
                    "tokens are accepted only from the local network",
                );
                let reason = HeaderValue::from_static("local-network-only");
                answer.headers_mut().insert(REFUSED, reason);
                answer
            }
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
            Self::NoWriteHeader => detail(StatusCode::FORBIDDEN, "missing x-requested-with header"),
            Self::TooLarge => detail(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large"),
            Self::NotJson(character) => {
                let place = vec![Place::Name("body"), Place::Number(character)];
                let problem = Problem::new("json_invalid", place, "JSON decode error".to_owned());
                detail(StatusCode::UNPROCESSABLE_ENTITY, [problem])
            }
            Self::InForm(problems) => detail(StatusCode::UNPROCESSABLE_ENTITY, Form { problems }),
            Self::Refused(status, why) => detail(status, why),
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
struct Form {
    #[serde(serialize_with = "as_object")]
    problems: Vec<(&'static str, &'static str)>,
}

fn as_object<S: Serializer>(
    problems: &[(&'static str, &'static str)],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(problems.iter().copied())
}

fn unauthorized(why: &str) -> Response {
    let mut answer = detail(StatusCode::UNAUTHORIZED, why);
    let bearer = HeaderValue::from_static("Bearer");
    answer.headers_mut().insert(WWW_AUTHENTICATE, bearer);
    answer
}

fn detail(status: StatusCode, detail: impl Serialize) -> Response {
    (status, Json(Refusal { detail })).into_response()
}

/// The answer to a method that a route doesn't take. `first` is the first method it takes, and
/// the only one that is named.
pub fn other_method(method: &Method, first: &Method) -> Response {
    // The Python server answers GET on every other path with a page of the web app, or with
    // this under /api.
    if method == Method::GET {
        return detail(StatusCode::NOT_FOUND, "Not Found");
    }
    let mut answer = detail(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed");
    let first = HeaderValue::from_str(first.as_str()).expect("a method's name is plain ASCII");
    answer.headers_mut().insert(ALLOW, first);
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
