//! What answers a request: the routes that have moved to Rust, and the Python server for the rest.

use std::path::Path;
use std::sync::Arc;

use axum::Router;

use crate::forward::forward;

/// The Unix socket the Python server listens on.
pub type PythonSocket = Arc<Path>;

/// Every route. None has moved yet, so all of them are forwarded.
pub fn app(python: PythonSocket) -> Router {
    Router::new().fallback(forward).with_state(python)
}
