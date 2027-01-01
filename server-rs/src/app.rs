//! What answers a request: the routes that have moved to Rust, and the Python server for the rest.

use std::path::Path as FilePath;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, State};
use axum::handler::Handler;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::response::Response;
use axum::routing::{MethodRouter, delete, get, patch, post, put};

use crate::accounts::machine_tokens::{add_token, list_tokens, revoke_token};
use crate::accounts::me::{change_password, get_me, update_me};
use crate::accounts::setup::{finish_setup, get_setup};
use crate::accounts::sign_in::{login, logout};
use crate::accounts::users::{add_user, list_users, update_user};
use crate::accounts::{Setup, Throttle};
use crate::answers::wrong_method;
use crate::api_docs;
use crate::app_settings::{get_group, reset_setting, save_group, test_home_assistant};
use crate::around::around;
use crate::callers::Admin;
use crate::catalog::{CatalogSync, get_catalog, get_sync_status, refresh_now};
use crate::clock::Clock;
use crate::cooldown::Cooldown;
use crate::database::Database;
use crate::devices::{
    add_device, delete_device, get_provisioning, heartbeat, list_devices, phone_seen,
    revoke_device, rotate_token, set_up_phone, unlink,
};
use crate::events::{list_events, undo_event};
use crate::health::get_health;
use crate::home_assistant::HomeAssistant;
use crate::inventory::{get_inventory, get_product};
use crate::mail::{MailSender, get_status, send_test_email};
use crate::mcp::answer_agent;
use crate::print_jobs::{list_people, list_print_jobs, set_person};
use crate::print_requests::{
    add_hold, add_photos, change_hold, change_owner, change_priority, collection_labels,
    collection_totals, correct_result, correct_usage, count_requests, create_collection,
    delete_collection, download, edit, edit_collection, get_collection, get_photo, get_request,
    label_collection, link_job, list_collections, list_requests, mark_next_to_print, move_request,
    put_job_in, put_request_in, remove_hold, remove_photo, set_grams, set_job_count, submit,
    take_job_out, unlink_job, upload, upload_photo,
};
use crate::printer::{
    PrinterLinks, add_printer, current_jobs, edit_printer, list_printers, printer_status,
    remove_printer, seed, test_printer, unpin,
};
use crate::products::{add_product, list_products, update_product};
use crate::push::{PushSender, VapidKeys, get_config, register, remove, send_test};
use crate::review::get_review;
use crate::review::resolve::{
    accept_event, accept_event_as_new, dismiss_likely_empty, dismiss_tag, keep_duplicate_separate,
    merge_duplicate, restore_duplicate, restore_likely_empty, restore_tag, unaccept_event,
};
use crate::scans::add_scan;
use crate::sealed::SettingsKey;
use crate::settings::Settings;
use crate::shopping_list::{
    add_by_hand, add_ordered, add_suggestion, bring_back, dismiss, dismiss_suggestion,
    get_shopping_list, remove_by_hand, set_on_order, set_size, suggest,
};
use crate::spools::{act_on_spool, add_spool, get_spool, list_spools, move_spools, update_spool};
use crate::stats::get_stats;
use crate::times::Time;
use crate::unrouted::{forward_the_api, web_app_or_nothing};
use crate::web_app::WebApp;

/// The Unix socket the Python server listens on.
pub type PythonSocket = Arc<FilePath>;

const TEST_EMAIL_GAP: Duration = Duration::from_secs(30);
const TEST_PHONE_NOTIFICATION_GAP: Duration = Duration::from_secs(30);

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
    pub push: Arc<PushSender>,
    /// For each phone.
    pub(crate) test_phone_notifications: Arc<Cooldown>,
    pub(crate) catalog: Arc<CatalogSync>,
    pub home_assistant: Arc<HomeAssistant>,
    pub printers: Arc<PrinterLinks>,
}

impl App {
    /// The database must be up to date (schema.rs), and the Python server not started: this makes
    /// the settings key and the VAPID keys if there are none, as that server would too, and adds
    /// the printers in PRINTERS that are new. Writes the setup code to the log if there is no Admin
    /// yet.
    pub async fn new(
        python: PythonSocket,
        settings: Settings,
        database: Database,
        web: WebApp,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, String> {
        let setup = Setup::start(&database, clock.clone()).await;
        let setup = setup.map_err(|failure| format!("first-start setup: {failure:?}"))?;
        SettingsKey::make_file(&settings)?;
        let keys = VapidKeys::read_or_make(&database, &settings, Time::of(clock.now())).await;
        let keys = keys.map_err(|failure| format!("phone notifications: {failure:?}"))?;
        let key = SettingsKey::of(&settings).map_err(|failure| format!("{failure:?}"))?;
        let now = Time::of(clock.now());
        let seeded = seed(&database, &key, &settings.printers.0, now).await;
        seeded.map_err(|failure| format!("adding the printers in PRINTERS: {failure:?}"))?;
        let settings = Arc::new(settings);
        let gap = TEST_PHONE_NOTIFICATION_GAP;
        Ok(Self {
            python,
            mail: MailSender::start(database.clone(), settings.clone(), clock.clone()),
            test_emails: Arc::new(Cooldown::new(TEST_EMAIL_GAP, clock.clone())),
            push: PushSender::start(keys, database.clone(), settings.clone(), clock.clone())?,
            test_phone_notifications: Arc::new(Cooldown::new(gap, clock.clone())),
            catalog: CatalogSync::new(database.clone(), settings.clone(), clock.clone())?,
            home_assistant: Arc::default(),
            printers: Arc::default(),
            settings,
            database,
            web: Arc::new(web),
            sign_ins: Arc::new(Throttle::new(clock.clone())),
            setup: Arc::new(setup),
            clock,
        })
    }

    pub(crate) fn clock(&self) -> Arc<dyn Clock> {
        self.clock.clone()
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
        .route("/api/v1/catalog", read_only(get(get_catalog)))
        .route(
            "/api/v1/catalog/sync",
            route(get(get_sync_status).post(refresh_now)),
        )
        .merge(shopping_list_routes())
        .merge(request_routes())
        .merge(print_job_routes())
        .merge(printer_routes())
        .merge(collection_routes())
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
        .route("/api/v1/devices", route(get(list_devices).post(add_device)))
        .route(
            "/api/v1/devices/{id}",
            route_without_get(delete(delete_device)),
        )
        .route(
            "/api/v1/devices/{id}/revoke",
            route_without_get(post(revoke_device)),
        )
        .route(
            "/api/v1/devices/{id}/rotate",
            route_without_get(post(rotate_token)),
        )
        // A scanner can have the ID `mine`, `heartbeat`, `unlink` or `provisioning`, and then
        // it is deleted at a path that also is another route's.
        .route(
            "/api/v1/devices/mine",
            route_without_get(post(set_up_phone).merge(delete_named("mine"))),
        )
        .route(
            "/api/v1/devices/heartbeat",
            route_without_get(post(heartbeat).merge(delete_named("heartbeat"))),
        )
        .route(
            "/api/v1/devices/unlink",
            route_without_get(post(unlink).merge(delete_named("unlink"))),
        )
        .route(
            "/api/v1/devices/provisioning",
            route(get(get_provisioning).merge(delete_named("provisioning"))),
        )
        .route(
            "/api/v1/devices/mine/{id}/seen",
            route_without_get(post(phone_seen)),
        )
        .route("/api/v1/push/config", read_only(get(get_config)))
        .route(
            "/api/v1/push/devices/{id}",
            route_without_get(put(register).delete(remove)),
        )
        .route(
            "/api/v1/push/devices/{id}/test",
            route_without_get(post(send_test)),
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
        .route(
            "/api/v1/settings/home-assistant/test",
            route_without_get(post(test_home_assistant).delete(reset_setting)),
        )
        .route("/mcp", mcp_route())
        .merge(api_docs::routes(&app))
        .fallback(unrouted)
        .with_state(app)
}

/// The MCP tools, for agents. A GET or a DELETE is for a session, which this server has none of: it
/// is refused, but only to a caller who may ask.
fn mcp_route() -> MethodRouter<App> {
    get(answer_agent)
        .post(answer_agent)
        .delete(answer_agent)
        .head(wrong_mcp_method)
        .fallback(wrong_mcp_method)
        .layer(from_fn(around))
}

async fn wrong_mcp_method() -> Response {
    wrong_method("GET, POST, DELETE")
}

/// Deleting the device with this ID, on a route that has no ID in its path.
fn delete_named(id: &'static str) -> MethodRouter<App> {
    delete(move |admin: Admin, app: State<App>| delete_device(admin, app, Path(id.to_owned())))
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

fn shopping_list_routes() -> Router<App> {
    Router::new()
        .route("/api/v1/shopping-list", read_only(get(get_shopping_list)))
        .route(
            "/api/v1/shopping-list/hand-reasons",
            route_without_get(post(add_by_hand)),
        )
        .route(
            "/api/v1/shopping-list/hand-reasons/{reason_id}",
            route_without_get(delete(remove_by_hand)),
        )
        .route(
            "/api/v1/shopping-list/items/{product_id}/ordered",
            route_without_get(post(add_ordered)),
        )
        .route(
            "/api/v1/shopping-list/items/{product_id}/on-order",
            route_without_get(put(set_on_order)),
        )
        .route(
            "/api/v1/shopping-list/items/{product_id}/size",
            route_without_get(put(set_size)),
        )
        .route(
            "/api/v1/shopping-list/items/{product_id}/dismiss",
            route_without_get(post(dismiss)),
        )
        .route(
            "/api/v1/shopping-list/items/{product_id}/bring-back",
            route_without_get(post(bring_back)),
        )
        .route(
            "/api/v1/shopping-list/suggestions",
            route_without_get(post(suggest)),
        )
        .route(
            "/api/v1/shopping-list/suggestions/{suggestion_id}/add",
            route_without_get(post(add_suggestion)),
        )
        .route(
            "/api/v1/shopping-list/suggestions/{suggestion_id}/dismiss",
            route_without_get(post(dismiss_suggestion)),
        )
}

fn request_routes() -> Router<App> {
    Router::new()
        .route("/api/v1/requests", route(get(list_requests).post(submit)))
        .route("/api/v1/requests/count", read_only(get(count_requests)))
        .route(
            "/api/v1/requests/{request_id}",
            route(get(get_request).patch(edit)),
        )
        // For other methods, this has the form of a request's path.
        .route(
            "/api/v1/requests/uploads",
            route(get(get_request).patch(edit).post(upload)),
        )
        .route(
            "/api/v1/requests/{request_id}/file",
            read_only(get(download)),
        )
        .route(
            "/api/v1/requests/{request_id}/priority",
            route_without_get(post(change_priority)),
        )
        .route(
            "/api/v1/requests/{request_id}/moves",
            route_without_get(post(move_request)),
        )
        .route(
            "/api/v1/requests/{request_id}/next-to-print",
            route_without_get(post(mark_next_to_print)),
        )
        .route(
            "/api/v1/requests/{request_id}/job-count",
            route_without_get(put(set_job_count)),
        )
        .route(
            "/api/v1/requests/{request_id}/choices/{choice_id}/grams",
            route_without_get(put(set_grams)),
        )
        .route(
            "/api/v1/requests/{request_id}/choices/{choice_id}/holds",
            route_without_get(post(add_hold)),
        )
        .route(
            "/api/v1/requests/{request_id}/holds/{hold_id}",
            route_without_get(put(change_hold).delete(remove_hold)),
        )
        // For other methods, this has the form of a request's path.
        .route(
            "/api/v1/requests/photo-uploads",
            route(get(get_request).patch(edit).post(upload_photo)),
        )
        .route(
            "/api/v1/requests/{request_id}/photos",
            route_without_get(post(add_photos)),
        )
        .route(
            "/api/v1/requests/{request_id}/photos/{photo_id}",
            route(get(get_photo).delete(remove_photo)),
        )
        .route(
            "/api/v1/requests/{request_id}/print-jobs",
            route_without_get(post(link_job)),
        )
        .route(
            "/api/v1/requests/{request_id}/print-jobs/{job_id}",
            route_without_get(delete(unlink_job)),
        )
        .route(
            "/api/v1/requests/{request_id}/collection",
            route_without_get(put(put_request_in)),
        )
}

fn collection_routes() -> Router<App> {
    Router::new()
        .route(
            "/api/v1/collections",
            route(get(list_collections).post(create_collection)),
        )
        // These two also have the form of a collection's path.
        .route(
            "/api/v1/collections/totals",
            route(
                get(collection_totals)
                    .patch(edit_collection)
                    .delete(delete_collection),
            ),
        )
        .route(
            "/api/v1/collections/labels",
            route(
                get(collection_labels)
                    .patch(edit_collection)
                    .delete(delete_collection),
            ),
        )
        .route(
            "/api/v1/collections/{collection_id}",
            route(
                get(get_collection)
                    .patch(edit_collection)
                    .delete(delete_collection),
            ),
        )
        .route(
            "/api/v1/collections/{collection_id}/owner",
            route_without_get(put(change_owner)),
        )
        .route(
            "/api/v1/collections/{collection_id}/labels",
            route_without_get(put(label_collection)),
        )
        .route(
            "/api/v1/collections/{collection_id}/print-jobs/{job_id}",
            route_without_get(put(put_job_in).delete(take_job_out)),
        )
}

fn print_job_routes() -> Router<App> {
    Router::new()
        .route("/api/v1/print-jobs", read_only(get(list_print_jobs)))
        .route("/api/v1/print-jobs/people", read_only(get(list_people)))
        .route(
            "/api/v1/print-jobs/{job_id}/person",
            route_without_get(put(set_person)),
        )
        .route(
            "/api/v1/print-jobs/{job_id}/result",
            route_without_get(put(correct_result)),
        )
        .route(
            "/api/v1/print-jobs/{job_id}/usage/{spool_id}",
            route_without_get(put(correct_usage)),
        )
}

fn printer_routes() -> Router<App> {
    Router::new()
        .route(
            "/api/v1/printers",
            route(get(list_printers).post(add_printer)),
        )
        // These two also have the form of a printer's path.
        .route(
            "/api/v1/printers/current-jobs",
            route(get(current_jobs).patch(edit_printer).delete(remove_printer)),
        )
        .route(
            "/api/v1/printers/status",
            route(
                get(printer_status)
                    .patch(edit_printer)
                    .delete(remove_printer),
            ),
        )
        .route(
            "/api/v1/printers/{printer_id}",
            route_without_get(patch(edit_printer).delete(remove_printer)),
        )
        .route(
            "/api/v1/printers/{printer_id}/test",
            route_without_get(post(test_printer)),
        )
        .route(
            "/api/v1/printers/{printer_id}/unpin",
            route_without_get(post(unpin)),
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
