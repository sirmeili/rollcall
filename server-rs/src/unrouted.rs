//! What answers a request that no route in `app.rs` takes.
//!
//! It is the web app's, or is refused.

use axum::extract::{Request, State};
use axum::http::Method;
use axum::response::{IntoResponse, Response};

use crate::answers::{Failure, wrong_method};
use crate::api_docs::first_method;
use crate::app::App;
use crate::paths::decoded;

/// Answer with a file or page of the web app, or say that there is nothing here.
pub async fn web_app_or_nothing(State(app): State<App>, request: Request) -> Response {
    let path = decoded(request.uri());
    if let Some(asset) = app.web.asset(&path) {
        return asset.answer(request.method(), request.headers());
    }
    if request.method() == Method::GET {
        if path == "/api" || path.starts_with("/api/") {
            // Without a web app, a path that only has other methods says so.
            return match first_method(&path) {
                Some(method) if !app.web.is_there() => wrong_method(method),
                _ => Failure::NotFound("Not Found").into_response(),
            };
        }
        return app.web.page(&path, request.headers());
    }
    match first_method(&path) {
        Some(method) => wrong_method(method),
        // Every path has a page.
        None if app.web.is_there() => wrong_method("GET"),
        None => Failure::NotFound("Not Found").into_response(),
    }
}
