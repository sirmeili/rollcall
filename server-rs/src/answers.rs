//! The answers to a request that can't be done. They have the bodies the Python server gives.

use std::fmt::Display;

use axum::Json;
use axum::body::Body;
use axum::http::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, WWW_AUTHENTICATE};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::query::Problem;

/// Tells the phone app that it is away from home, so it keeps its scans for later.
const REFUSED: HeaderName = HeaderName::from_static("x-rollcall-refused");

/// Why a request isn't done. A handler returns it with `?`, and it becomes the answer.
#[derive(Debug)]
pub enum Failure {
    NotSignedIn,
    TokenFromOutside,
    ScannerMayNot,
    TooLarge,
    /// There is no such thing, or nothing at this path. The text says what.
    NotFound(&'static str),
    /// What is wrong with the values in the URL.
    Invalid(Vec<Problem>),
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
            Self::NotSignedIn => {
                let mut answer = detail(StatusCode::UNAUTHORIZED, "Not signed in or invalid token");
                let bearer = HeaderValue::from_static("Bearer");
                answer.headers_mut().insert(WWW_AUTHENTICATE, bearer);
                answer
            }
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
            Self::TooLarge => detail(StatusCode::PAYLOAD_TOO_LARGE, "Request body too large"),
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

fn detail(status: StatusCode, detail: impl Serialize) -> Response {
    (status, Json(Refusal { detail })).into_response()
}

/// The answer to any other method on a route that can only be read.
pub async fn only_get() -> Response {
    wrong_method("GET")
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
