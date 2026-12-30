//! What answers a request: the routes that have moved to Rust, and the Python server for the rest.

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::middleware::from_fn;
use axum::routing::{MethodRouter, get, patch, post};

use crate::answers::only_get;
use crate::around::around;
use crate::database::Database;
use crate::events::list_events;
use crate::forward::forward;
use crate::health::get_health;
use crate::inventory::{get_inventory, get_product};
use crate::products::list_products;
use crate::review::get_review;
use crate::settings::Settings;
use crate::spools::{get_spool, list_spools};
use crate::stats::get_stats;

/// The Unix socket the Python server listens on.
pub type PythonSocket = Arc<Path>;

/// What the routes use. Every request gets its own copy, which costs little: the parts are shared.
#[derive(Clone)]
pub struct App {
    pub python: PythonSocket,
    pub settings: Arc<Settings>,
    pub database: Database,
}

/// Every route.
pub fn routes(app: App) -> Router {
    Router::new()
        .route("/api/v1/health", read_only(get(get_health)))
        .route("/api/v1/inventory", read_only(get(get_inventory)))
        .route("/api/v1/events", read_only(get(list_events)))
        .route("/api/v1/review", read_only(get(get_review)))
        .route("/api/v1/stats", read_only(get(get_stats)))
        // Adding and changing products and spools is still the Python server's.
        .route(
            "/api/v1/products",
            read_only(get(list_products)).merge(post(forward)),
        )
        .route(
            "/api/v1/products/{id}",
            read_only(get(get_product)).merge(patch(forward)),
        )
        .route(
            "/api/v1/spools",
            read_only(get(list_spools)).merge(post(forward).patch(forward)),
        )
        .route(
            "/api/v1/spools/{id}",
            read_only(get(get_spool)).merge(patch(forward)),
        )
        .fallback(forward)
        .with_state(app)
}

/// A route of Rust's own that is only read, with GET. axum would answer HEAD too, but the Python
/// server doesn't.
fn read_only(get: MethodRouter<App>) -> MethodRouter<App> {
    get.head(only_get).fallback(only_get).layer(from_fn(around))
}
