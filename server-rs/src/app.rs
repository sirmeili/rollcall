//! What answers a request: the routes that have moved to Rust, and the Python server for the rest.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::handler::Handler;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::{MethodRouter, any, delete, get, patch, post};

use crate::accounts::machine_tokens::{add_token, list_tokens, revoke_token};
use crate::accounts::me::{change_password, get_me, update_me};
use crate::accounts::setup::{finish_setup, get_setup};
use crate::accounts::sign_in::{login, logout};
use crate::accounts::users::{add_user, list_users, update_user};
use crate::accounts::{Setup, Throttle};
use crate::api_docs;
use crate::app_settings::{get_group, reset_setting, save_group};
use crate::around::around;
use crate::clock::Clock;
use crate::cooldown::Cooldown;
use crate::database::Database;
use crate::events::{list_events, undo_event};
use crate::forward::forward;
use crate::health::get_health;
use crate::inventory::{get_inventory, get_product};
use crate::mail::{MailSender, get_status, send_test_email};
use crate::products::{add_product, list_products, update_product};
use crate::review::get_review;
use crate::review::resolve::{
    accept_event, accept_event_as_new, dismiss_likely_empty, dismiss_tag, keep_duplicate_separate,
    merge_duplicate, restore_duplicate, restore_likely_empty, restore_tag, unaccept_event,
};
use crate::scans::add_scan;
use crate::settings::Settings;
use crate::spools::{act_on_spool, add_spool, get_spool, list_spools, move_spools, update_spool};
use crate::stats::get_stats;
use crate::times::Time;
use crate::unrouted::{forward_the_api, web_app_or_nothing};
use crate::web_app::WebApp;

/// The Unix socket the Python server listens on.
pub type PythonSocket = Arc<Path>;

const TEST_EMAIL_GAP: Duration = Duration::from_secs(30);

/// What the routes use. Every request gets its own copy, which costs little: the parts are shared.
#[derive(Clone)]
pub struct App {
    pub(crate) python: PythonSocket,
    pub(crate) settings: Arc<Settings>,
    pub(crate) database: Database,
    pub(crate) web: Arc<WebApp>,
    clock: Arc<dyn Clock>,
    /// Wrong passwords.
    pub(crate) sign_ins: Arc<Throttle>,
    pub(crate) setup: Arc<Setup>,
    pub mail: Arc<MailSender>,
    pub(crate) test_emails: Arc<Cooldown>,
}

impl App {
    /// The database must be up to date (schema.rs). Writes the setup code to the log if there is
    /// no Admin yet.
    pub async fn new(
        python: PythonSocket,
        settings: Settings,
        database: Database,
        web: WebApp,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, String> {
        let setup = Setup::start(&database, clock.clone()).await;
        let setup = setup.map_err(|failure| format!("first-start setup: {failure:?}"))?;
        let settings = Arc::new(settings);
        Ok(Self {
            python,
            mail: MailSender::start(database.clone(), settings.clone(), clock.clone()),
            test_emails: Arc::new(Cooldown::new(TEST_EMAIL_GAP, clock.clone())),
            settings,
            database,
            web: Arc::new(web),
            sign_ins: Arc::new(Throttle::new(clock.clone())),
            setup: Arc::new(setup),
            clock,
        })
    }

    pub(crate) fn now(&self) -> Time {
        Time::of(self.clock.now())
    }
}

/// Every route that Rust has. A request for any other route of the API goes to the Python server
/// (`unrouted.rs`), so a route that moves is only added here.
pub fn routes(app: App) -> Router {
    let unrouted = web_app_or_nothing
        .layer(from_fn(around))
        .layer(from_fn_with_state(app.clone(), forward_the_api));
    Router::new()
        .route("/api/v1/health", read_only(get(get_health)))
        .route("/api/v1/inventory", read_only(get(get_inventory)))
        .route("/api/v1/events", read_only(get(list_events)))
        .route("/api/v1/review", read_only(get(get_review)))
        .route("/api/v1/stats", read_only(get(get_stats)))
        .route(
            "/api/v1/products",
            route(get(list_products).post(add_product)),
        )
        .route(
            "/api/v1/products/{product_id}",
            route(get(get_product).patch(update_product)),
        )
        .route(
            "/api/v1/spools",
            route(get(list_spools).post(add_spool).patch(move_spools)),
        )
        .route(
            "/api/v1/spools/{spool_id}",
            route(get(get_spool).patch(update_spool)),
        )
        .route(
            "/api/v1/spools/{spool_id}/events",
            route_without_get(post(act_on_spool)),
        )
        .route("/api/v1/scans", route_without_get(post(add_scan)))
        .route(
            "/api/v1/events/{event_id}/revert",
            route_without_get(post(undo_event)),
        )
        .merge(review_routes())
        .route("/api/v1/auth/login", route_without_get(post(login)))
        .route("/api/v1/auth/logout", route_without_get(post(logout)))
        .route("/api/v1/auth/me", route(get(get_me).patch(update_me)))
        .route(
            "/api/v1/auth/password",
            route_without_get(post(change_password)),
        )
        .route("/api/v1/setup", route(get(get_setup).post(finish_setup)))
        .route("/api/v1/users", route(get(list_users).post(add_user)))
        .route(
            "/api/v1/users/{user_id}",
            route_without_get(patch(update_user)),
        )
        .route("/api/v1/tokens", route(get(list_tokens).post(add_token)))
        .route(
            "/api/v1/tokens/{token_id}",
            route_without_get(delete(revoke_token)),
        )
        // The Home Assistant settings are still the Python server's.
        .route("/api/v1/settings/home-assistant", any(unrouted.clone()))
        .route(
            "/api/v1/settings/home-assistant/{key}",
            any(unrouted.clone()),
        )
        .route(
            "/api/v1/settings/{group}",
            route(get(get_group).put(save_group)),
        )
        .route(
            "/api/v1/settings/{group}/{key}",
            route_without_get(delete(reset_setting)),
        )
        // The next two paths also have the form of a setting's, which no setting has.
        .route(
            "/api/v1/settings/email/status",
            route(get(get_status).delete(reset_setting)),
        )
        .route(
            "/api/v1/settings/email/test",
            route_without_get(post(send_test_email).delete(reset_setting)),
        )
        // Not in the API's document, so it is named here until it moves.
        .route("/mcp", any(forward))
        .merge(api_docs::routes(&app))
        .fallback(unrouted)
        .with_state(app)
}

/// What can be done about each thing that `/api/v1/review` shows.
fn review_routes() -> Router<App> {
    Router::new()
        .route(
            "/api/v1/review/events/{event_id}/accept",
            route_without_get(post(accept_event)),
        )
        .route(
            "/api/v1/review/events/{event_id}/accept-as-new",
            route_without_get(post(accept_event_as_new)),
        )
        .route(
            "/api/v1/review/events/{event_id}/unaccept",
            route_without_get(post(unaccept_event)),
        )
        .route(
            "/api/v1/review/tags/{uid}/dismiss",
            route_without_get(post(dismiss_tag)),
        )
        .route(
            "/api/v1/review/tags/{uid}/restore",
            route_without_get(post(restore_tag)),
        )
        .route(
            "/api/v1/review/spools/{spool_id}/dismiss",
            route_without_get(post(dismiss_likely_empty)),
        )
        .route(
            "/api/v1/review/spools/{spool_id}/restore",
            route_without_get(post(restore_likely_empty)),
        )
        .route(
            "/api/v1/review/duplicates/{duplicate_id}/same-product",
            route_without_get(post(merge_duplicate)),
        )
        .route(
            "/api/v1/review/duplicates/{duplicate_id}/keep-separate",
            route_without_get(post(keep_duplicate_separate)),
        )
        .route(
            "/api/v1/review/duplicates/{duplicate_id}/restore",
            route_without_get(post(restore_duplicate)),
        )
}

/// A route of Rust's own that is only read, with GET.
fn read_only(get: MethodRouter<App>) -> MethodRouter<App> {
    route(get)
}

/// A route of Rust's own that GET and maybe other methods have. Any other method is refused as on
/// a path that no route has. axum would answer HEAD like GET, but the Python server doesn't.
fn route(methods: MethodRouter<App>) -> MethodRouter<App> {
    methods
        .head(web_app_or_nothing)
        .fallback(web_app_or_nothing)
        .layer(from_fn(around))
}

/// A route of Rust's own that GET doesn't have. It is refused here, because axum adds its own
/// `Allow` header to what a fallback answers.
fn route_without_get(methods: MethodRouter<App>) -> MethodRouter<App> {
    route(methods.get(web_app_or_nothing))
}
