//! `/openapi.json`, which describes the API, and the pages that show it: `/docs`, `/redoc` and
//! the page `/docs` signs in with. Only clients on the LAN get them (ADR-0006).
//!
//! The document is the file `openapi.json`, for the routes in both processes. A route that moves
//! to Rust changes nothing in it. A change to the API is made there by hand, as FastAPI
//! writes it for the routes Python still has (server/tests/test_api_docs.py compares them).

mod described;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::HeaderValue;
use axum::http::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::answers::{Failure, wrong_method};
use crate::app::App;
use crate::around::{add_headers, around};
use crate::client::is_on_lan;
use crate::forward::Peer;

pub use described::{first_method, is_described};

const DOCUMENT: &str = include_str!("openapi.json");
const HTML: &str = "text/html; charset=utf-8";

/// The pages load Swagger UI and ReDoc from a CDN, so their policy is looser than the app's.
const POLICY: &str = "default-src 'self'; \
     script-src 'self' 'unsafe-inline' https://cdn.jsdelivr.net; \
     style-src 'self' 'unsafe-inline' https://cdn.jsdelivr.net https://fonts.googleapis.com; \
     font-src 'self' https://fonts.gstatic.com; \
     img-src 'self' data: https://fastapi.tiangolo.com https://cdn.redoc.ly; \
     worker-src 'self' blob:; connect-src 'self'; object-src 'none'; frame-ancestors 'none'";

pub fn routes(app: &App) -> Router<App> {
    let document = Bytes::from(without_spaces(DOCUMENT));
    // Not `get(...)` alone: axum would put an `Allow` header on every other answer to a wrong
    // method, also on the 404 for a client from outside the LAN.
    let only_read = || any(|| async { wrong_method("GET, HEAD") });
    Router::new()
        .route(
            "/openapi.json",
            only_read().get(|| async move { page("application/json", document) }),
        )
        .route(
            "/docs",
            only_read().get(|| async { page(HTML, include_str!("docs.html")) }),
        )
        .route(
            "/docs/oauth2-redirect",
            only_read().get(|| async { page(HTML, include_str!("oauth2-redirect.html")) }),
        )
        .route(
            "/redoc",
            only_read().get(|| async { page(HTML, include_str!("redoc.html")) }),
        )
        .route_layer(from_fn(around))
        .route_layer(from_fn_with_state(app.clone(), only_on_the_lan))
}

/// What the document calls its schemas: the models that the routes take and give.
pub fn models() -> Result<Map<String, Value>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Document {
        components: Components,
    }
    #[derive(Deserialize)]
    struct Components {
        schemas: Map<String, Value>,
    }
    let document: Document = serde_json::from_str(DOCUMENT)?;
    Ok(document.components.schemas)
}

fn page(content_type: &'static str, text: impl IntoResponse) -> Response {
    let mut answer = text.into_response();
    let content_type = HeaderValue::from_static(content_type);
    answer.headers_mut().insert(CONTENT_TYPE, content_type);
    answer
}

/// Comes before everything else, the largest body included, so that no answer tells a client
/// from outside that there is something here.
async fn only_on_the_lan(State(app): State<App>, request: Request, next: Next) -> Response {
    let peer = request.extensions().get::<Peer>();
    let on_lan =
        peer.is_some_and(|Peer(peer)| is_on_lan(peer.ip(), request.headers(), &app.settings));
    let mut answer = if on_lan {
        next.run(request).await
    } else {
        let mut answer = Failure::NotFound("Not Found").into_response();
        add_headers(answer.headers_mut());
        answer
    };
    let policy = HeaderValue::from_static(POLICY);
    answer.headers_mut().insert(CONTENT_SECURITY_POLICY, policy);
    answer
}

/// JSON without the spaces and new lines that only make it easier to read.
fn without_spaces(json: &str) -> String {
    let mut short = String::with_capacity(json.len());
    let mut in_text = false;
    let mut after_backslash = false;
    for character in json.chars() {
        if in_text || !character.is_ascii_whitespace() {
            short.push(character);
        }
        if character == '"' && !after_backslash {
            in_text = !in_text;
        }
        after_backslash = character == '\\' && !after_backslash;
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_spaces_between_values_go() {
        let json = "{\n  \"a b\": [1, \"c \\\" d\\\\\", \" e\"],\r\n\t\"é \": null\n}\n";

        assert_eq!(
            without_spaces(json),
            r#"{"a b":[1,"c \" d\\"," e"],"é ":null}"#
        );
    }
}
