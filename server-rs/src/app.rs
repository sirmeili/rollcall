//! What answers a request: the routes that have moved to Rust, and the Python server for the rest.

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::handler::Handler;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::{MethodRouter, any, get, post};

use crate::answers::only_get;
use crate::api_docs;
use crate::around::around;
use crate::database::Database;
use crate::forward::forward;
use crate::health::get_health;
use crate::settings::Settings;
use crate::spools::list_spools;
use crate::unrouted::{forward_the_api, web_app_or_nothing};
use crate::web_app::WebApp;

/// The Unix socket the Python server listens on.
pub type PythonSocket = Arc<Path>;

/// What the routes use. Every request gets its own copy, which costs little: the parts are shared.
#[derive(Clone)]
pub struct App {
    pub python: PythonSocket,
    pub settings: Arc<Settings>,
    pub database: Database,
    pub web: Arc<WebApp>,
}

/// Every route that Rust has. A request for any other route of the API goes to the Python server
/// (`unrouted.rs`), so a route that moves is only added here.
pub fn routes(app: App) -> Router {
    let unrouted = web_app_or_nothing
        .layer(from_fn(around))
        .layer(from_fn_with_state(app.clone(), forward_the_api));
    Router::new()
        .route("/api/v1/health", read_only(get(get_health)))
        // Adding and changing spools is still the Python server's.
        .route(
            "/api/v1/spools",
            read_only(get(list_spools)).merge(post(forward).patch(forward)),
        )
        // Not in the API's document, so it is named here until it moves.
        .route("/mcp", any(forward))
        .merge(api_docs::routes(&app))
        .fallback(unrouted)
        .with_state(app)
}

/// A route of Rust's own that is only read, with GET. axum would answer HEAD too, but the Python
/// server doesn't.
fn read_only(get: MethodRouter<App>) -> MethodRouter<App> {
    get.head(only_get).fallback(only_get).layer(from_fn(around))
}
