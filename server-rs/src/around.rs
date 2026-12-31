//! What happens around every route that Rust answers, as it does around the Python server's.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header::{
    CONTENT_LENGTH, CONTENT_SECURITY_POLICY, REFERRER_POLICY, SET_COOKIE, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::answers::Failure;
use crate::body::UploadBody;
use crate::callers::RenewedCookie;

/// The largest body a request may have, in bytes, unless its route takes a file.
pub const LARGEST_BODY: usize = 16 * 1024;

pub const POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'self'; \
     form-action 'self'; frame-ancestors 'none'";

/// On every answer. `X-RollCall` tells a paired phone that the server itself answered, not a
/// proxy in front of it.
const HEADERS: [(HeaderName, &str); 5] = [
    (HeaderName::from_static("x-rollcall"), "1"),
    (X_FRAME_OPTIONS, "DENY"),
    (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (REFERRER_POLICY, "no-referrer"),
    (CONTENT_SECURITY_POLICY, POLICY),
];

pub async fn around(request: Request, next: Next) -> Response {
    around_with(LARGEST_BODY, request, next).await
}

/// The same for a route that takes a file of at most `largest` bytes. If the answer comes before
/// all of it was read, the client is still sending, and gets to read the answer (body.rs).
pub async fn around_upload(
    State(largest): State<usize>,
    request: Request,
    next: Next,
) -> Response {
    let request = request.map(|body| Body::new(UploadBody::new(body)));
    around_with(largest, request, next).await
}

async fn around_with(largest: usize, mut request: Request, next: Next) -> Response {
    let renewed = RenewedCookie::default();
    request.extensions_mut().insert(renewed.clone());

    let mut answer = if is_too_large(&request, largest) {
        Failure::TooLarge.into_response()
    } else {
        next.run(request).await
    };

    // The server isn't working as it should, so it doesn't say that it answered. A 503 is a
    // route's own refusal.
    if [StatusCode::INTERNAL_SERVER_ERROR, StatusCode::BAD_GATEWAY].contains(&answer.status()) {
        return answer;
    }
    if let Some(cookie) = renewed.0.get() {
        answer.headers_mut().append(SET_COOKIE, cookie.clone());
    }
    add_headers(answer.headers_mut());
    answer
}

/// Add the headers that every answer has. One that the answer has already stays, such as the
/// web app's own policy.
pub fn add_headers(headers: &mut HeaderMap) {
    for (name, value) in HEADERS {
        let value = HeaderValue::from_static(value);
        headers.entry(name).or_insert(value);
    }
}

/// Going by the length the request declares. A body without one is counted as it is read
/// (sent.rs).
fn is_too_large(request: &Request, largest: usize) -> bool {
    let Some(length) = request.headers().get(CONTENT_LENGTH) else {
        return false;
    };
    let length: Option<usize> = length.to_str().ok().and_then(|text| text.parse().ok());
    length.is_none_or(|length| length > largest)
}
