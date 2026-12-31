//! What happens around every route that Rust answers, as it does around the Python server's.

use axum::extract::Request;
use axum::http::header::{
    CONTENT_LENGTH, CONTENT_SECURITY_POLICY, REFERRER_POLICY, SET_COOKIE, X_CONTENT_TYPE_OPTIONS,
    X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::answers::Failure;
use crate::body::UploadBody;
use crate::callers::RenewedCookie;

/// The largest body a request may have, in bytes, unless it is a file.
pub const LARGEST_BODY: usize = 16 * 1024;
/// The largest model file. Cloudflare lets no more than 100 MB through.
pub const LARGEST_MODEL_FILE: usize = 95 * 1024 * 1024;
pub const LARGEST_PHOTO: usize = 20 * 1024 * 1024;
/// Where a file is sent to, and the largest that may be.
const FILES: [(&str, usize); 2] = [
    ("/api/v1/requests/uploads", LARGEST_MODEL_FILE),
    ("/api/v1/requests/photo-uploads", LARGEST_PHOTO),
];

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

pub async fn around(mut request: Request, next: Next) -> Response {
    let renewed = RenewedCookie::default();
    request.extensions_mut().insert(renewed.clone());

    let mut answer = if is_too_large(&request) {
        // Dropping this reads the rest, or the client wouldn't see the answer.
        drop(UploadBody::new(request.into_body()));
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

fn largest(request: &Request) -> usize {
    let file = FILES.iter().find(|(path, _)| *path == request.uri().path());
    match file {
        Some((_, largest)) if request.method() == Method::POST => *largest,
        _ => LARGEST_BODY,
    }
}

/// Going by the length the request declares. A body without one is counted as it is read
/// (sent.rs, print_requests/uploading.rs).
fn is_too_large(request: &Request) -> bool {
    let Some(length) = request.headers().get(CONTENT_LENGTH) else {
        return false;
    };
    let length: Option<usize> = length.to_str().ok().and_then(|text| text.parse().ok());
    length.is_none_or(|length| length > largest(request))
}
