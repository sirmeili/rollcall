//! What answers a request: the routes that have moved to Rust, and the Python server for the rest.

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::http::Method;
use axum::middleware::from_fn;
use axum::routing::{MethodRouter, delete, get, patch, post};

use crate::accounts::machine_tokens::{add_token, list_tokens, revoke_token};
use crate::accounts::me::{change_password, get_me, update_me};
use crate::accounts::setup::{finish_setup, get_setup};
use crate::accounts::sign_in::{login, logout};
use crate::accounts::users::{add_user, list_users, update_user};
use crate::accounts::{Setup, Throttle};
use crate::answers::other_method;
use crate::around::around;
use crate::clock::Clock;
use crate::database::Database;
use crate::forward::forward;
use crate::health::get_health;
use crate::settings::Settings;
use crate::spools::list_spools;
use crate::times::Time;

/// The Unix socket the Python server listens on.
pub type PythonSocket = Arc<Path>;

/// What the routes use. Every request gets its own copy, which costs little: the parts are shared.
#[derive(Clone)]
pub struct App {
    pub(crate) python: PythonSocket,
    pub(crate) settings: Arc<Settings>,
    pub(crate) database: Database,
    clock: Arc<dyn Clock>,
    /// Wrong passwords.
    pub(crate) sign_ins: Arc<Throttle>,
    pub(crate) setup: Arc<Setup>,
}

impl App {
    /// The database must be up to date (schema.rs). Writes the setup code to the log if there is
    /// no Admin yet.
    pub async fn new(
        python: PythonSocket,
        settings: Settings,
        database: Database,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, String> {
        let setup = Setup::start(&database, clock.clone()).await;
        let setup = setup.map_err(|failure| format!("first-start setup: {failure:?}"))?;
        Ok(Self {
            python,
            settings: Arc::new(settings),
            database,
            sign_ins: Arc::new(Throttle::new(clock.clone())),
            setup: Arc::new(setup),
            clock,
        })
    }

    pub(crate) fn now(&self) -> Time {
        Time::of(self.clock.now())
    }
}

/// Every route.
pub fn routes(app: App) -> Router {
    Router::new()
        .route("/api/v1/health", read_only(get(get_health)))
        // Adding and changing spools is still the Python server's.
        .route(
            "/api/v1/spools",
            read_only(get(list_spools)).merge(post(forward).patch(forward)),
        )
        .route("/api/v1/auth/login", route(Method::POST, post(login)))
        .route("/api/v1/auth/logout", route(Method::POST, post(logout)))
        .route(
            "/api/v1/auth/me",
            route(Method::GET, get(get_me).patch(update_me)),
        )
        .route(
            "/api/v1/auth/password",
            route(Method::POST, post(change_password)),
        )
        .route(
            "/api/v1/setup",
            route(Method::GET, get(get_setup).post(finish_setup)),
        )
        .route(
            "/api/v1/users",
            route(Method::GET, get(list_users).post(add_user)),
        )
        .route(
            "/api/v1/users/{user_id}",
            route(Method::PATCH, patch(update_user)),
        )
        .route(
            "/api/v1/tokens",
            route(Method::GET, get(list_tokens).post(add_token)),
        )
        .route(
            "/api/v1/tokens/{token_id}",
            route(Method::DELETE, delete(revoke_token)),
        )
        .fallback(forward)
        .with_state(app)
}

/// A route of Rust's own that is only read, with GET.
fn read_only(get: MethodRouter<App>) -> MethodRouter<App> {
    route(Method::GET, get)
}

/// A route of Rust's own. A request with another method is told the `first` one it takes. axum
/// would answer HEAD like GET, but the Python server doesn't.
fn route(first: Method, methods: MethodRouter<App>) -> MethodRouter<App> {
    let answers_get = first == Method::GET;
    let other = move |method: Method| async move { other_method(&method, &first) };
    // Named here, because axum adds its own `Allow` header to what the fallback answers.
    let methods = if answers_get {
        methods
    } else {
        methods.get(other.clone())
    };
    methods
        .head(other.clone())
        .fallback(other)
        .layer(from_fn(around))
}
