//! The printers' routes.
//!
//! - For Admins, on the Devices page: add, change, test and remove a printer, and see whether it
//!   is online, its pinned certificate and its AMS slots. The access code is only ever sent to the
//!   server: no answer or log line has it.
//! - For Editors and Admins: what each printer does now, as its link last heard it, with the print
//!   request that its job belongs to, and the one marked next to print on it (the Printer page);
//!   and the same beside its AMS slots, for scripts. A Viewer reads neither (ADR-0017).

use std::collections::HashMap;

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use serde::Serialize;
use sqlx::SqliteConnection;

use super::connection::Printer;
use super::job::{Job, State as JobState};
use super::jobs::recorded;
use super::link::{LinkState, LinkStatus};
use super::probe::{Check, check};
use super::report::Slot;
use super::saved::{open_access_code, seal_access_code};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Admin, Caller, Editor};
use crate::fields::{Mistake, any_text, trimmed_text};
use crate::json::Json as Given;
use crate::print_requests::{JobRequest, next_to_print_on, requests_of_jobs};
use crate::products::{self, Product};
use crate::query::{id_in_path, number_before_last, refused};
use crate::sealed::SettingsKey;
use crate::sent::Sent;
use crate::times::Time;
use crate::values::{not_like, number_between};

/// A printer that reported in the last 5 minutes is online. One that is connected reports at
/// least that often: everything the first time, then what changes, and everything every 30
/// minutes.
const ONLINE_FOR: time::Duration = time::Duration::minutes(5);
const NO_SUCH_PRINTER: Failure = Failure::NotFound("no such printer");
const HOST_PATTERN: &str = r"^[A-Za-z0-9.:\[\]-]+$";
const SERIAL_PATTERN: &str = "^[A-Za-z0-9_-]{1,32}$";
const DEFAULT_PORT: i64 = 8883;

/// A printer's link as the API shows it.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Connection {
    Starting,
    Connected,
    Disconnected,
    PinMismatch,
    /// Without an access code that can be used, it has no link.
    NotConfigured,
}

impl Connection {
    fn of(status: Option<&LinkStatus>) -> Self {
        match status.map(|status| status.state) {
            None => Self::NotConfigured,
            Some(LinkState::Starting) => Self::Starting,
            Some(LinkState::Connected) => Self::Connected,
            Some(LinkState::Disconnected) => Self::Disconnected,
            Some(LinkState::PinMismatch) => Self::PinMismatch,
        }
    }
}

#[derive(Serialize)]
struct SlotSpool {
    id: i64,
    state: String,
    product: Product,
}

#[derive(Serialize)]
pub struct SlotOut {
    ams_index: i64,
    tray_index: i64,
    filament_type: Option<String>,
    color_rgba: Option<String>,
    remaining_pct: Option<i64>,
    /// None for an empty slot, or a spool without a tag.
    spool: Option<SlotSpool>,
    updated_at: Time,
}

#[derive(Serialize)]
pub struct PrinterOut {
    id: i64,
    name: String,
    host: String,
    port: i64,
    serial: String,
    /// False without an access code that can be used: it isn't connected to.
    configured: bool,
    access_code_set: bool,
    /// An access code that this server's key can't open: it must be entered again.
    access_code_unreadable: bool,
    connection: Connection,
    online: bool,
    last_report_at: Option<Time>,
    pinned_sha256: Option<String>,
    presented_sha256: Option<String>,
    slots: Vec<SlotOut>,
}

/// A printer as it is stored.
struct Row {
    id: i64,
    name: String,
    host: String,
    port: i64,
    serial: String,
    access_code: Option<String>,
    cert_sha256: Option<String>,
    last_report_at: Option<Time>,
}

fn is_online(row: &Row, now: Time) -> bool {
    row.last_report_at
        .is_some_and(|heard| now.since(heard) <= ONLINE_FOR)
}

/// Every printer by name, or the one with this ID.
async fn rows(database: &mut SqliteConnection, only: Option<i64>) -> Result<Vec<Row>, Failure> {
    let rows = sqlx::query_as!(
        Row,
        r#"SELECT id AS "id!", name, host, port, serial, access_code, cert_sha256,
                  last_report_at AS "last_report_at: Time"
           FROM printer WHERE ?1 IS NULL OR id = ?1 ORDER BY name, id"#,
        only
    )
    .fetch_all(database)
    .await?;
    Ok(rows)
}

async fn row(database: &mut SqliteConnection, id: i64) -> Result<Row, Failure> {
    rows(database, Some(id)).await?.pop().ok_or(NO_SUCH_PRINTER)
}

/// The AMS slots of these printers, by printer, each with the spool in it.
async fn slots(
    database: &mut SqliteConnection,
    printers: &[i64],
) -> Result<HashMap<i64, Vec<SlotOut>>, Failure> {
    let printers = serde_json::json!(printers).to_string();
    let rows = sqlx::query!(
        r#"SELECT printer_id, ams_index, tray_index, filament_type, color_rgba,
                  printer_slot.remaining_pct, updated_at AS "updated_at: Time",
                  spool.id AS "spool_id?", spool.state AS "state?",
                  spool.product_id AS "product_id?"
           FROM printer_slot LEFT JOIN spool ON spool.id = spool_id
           WHERE printer_id IN (SELECT value FROM json_each(?))
           ORDER BY printer_id, ams_index, tray_index"#,
        printers
    )
    .fetch_all(&mut *database)
    .await?;
    let ids: Vec<i64> = rows.iter().filter_map(|row| row.product_id).collect();
    let products: HashMap<i64, Product> = products::read(database, &ids)
        .await?
        .into_iter()
        .map(|product| (product.id, product))
        .collect();
    let mut slots: HashMap<i64, Vec<SlotOut>> = HashMap::new();
    for row in rows {
        let spool = match (row.spool_id, row.product_id) {
            (Some(id), Some(product)) => {
                let product = products
                    .get(&product)
                    .cloned()
                    .ok_or(Failure::broken("a spool's product", "it is gone"))?;
                Some(SlotSpool {
                    id,
                    state: row.state.unwrap_or("unknown".to_owned()),
                    product,
                })
            }
            _ => None,
        };
        slots.entry(row.printer_id).or_default().push(SlotOut {
            ams_index: row.ams_index,
            tray_index: row.tray_index,
            filament_type: row.filament_type,
            color_rgba: row.color_rgba,
            remaining_pct: row.remaining_pct,
            spool,
            updated_at: row.updated_at,
        });
    }
    Ok(slots)
}

async fn shown(
    app: &App,
    database: &mut SqliteConnection,
    rows: Vec<Row>,
) -> Result<Vec<PrinterOut>, Failure> {
    let key = SettingsKey::of(&app.settings)?;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let mut slots = slots(database, &ids).await?;
    let now = app.now();
    let shown = rows.into_iter().map(|row| {
        let link = app.printers.status(row.id);
        let sealed = row.access_code.as_deref().filter(|code| !code.is_empty());
        let unreadable = sealed.is_some() && open_access_code(&key, row.id, sealed).is_none();
        PrinterOut {
            online: is_online(&row, now),
            configured: link.is_some(),
            access_code_set: sealed.is_some(),
            access_code_unreadable: unreadable,
            connection: Connection::of(link.as_ref()),
            presented_sha256: link.and_then(|link| link.presented),
            slots: slots.remove(&row.id).unwrap_or_default(),
            id: row.id,
            name: row.name,
            host: row.host,
            port: row.port,
            serial: row.serial,
            last_report_at: row.last_report_at,
            pinned_sha256: row.cert_sha256,
        }
    });
    Ok(shown.collect())
}

async fn one(app: &App, id: i64) -> Result<PrinterOut, Failure> {
    let mut database = app.database.connections().acquire().await?;
    let row = row(&mut database, id).await?;
    let mut shown = shown(app, &mut database, vec![row]).await?;
    shown.pop().ok_or(NO_SUCH_PRINTER)
}

fn who(caller: &Caller) -> String {
    caller
        .user_id()
        .map_or("None".to_owned(), |user| user.to_string())
}

/// `GET /api/v1/printers`
pub async fn list_printers(
    _: Admin,
    State(app): State<App>,
) -> Result<Json<Vec<PrinterOut>>, Failure> {
    let mut database = app.database.connections().acquire().await?;
    let rows = rows(&mut database, None).await?;
    Ok(Json(shown(&app, &mut database, rows).await?))
}

// --- What an Admin sends -----------------------------------------------------------------------

/// A host name, or an IPv4 or IPv6 address: no scheme, path or user.
fn host(value: Given) -> Result<String, Mistake> {
    let host = trimmed_text(1, 255)(value)?;
    let allowed = |c: char| c.is_ascii_alphanumeric() || ".:[]-".contains(c);
    if host.chars().all(allowed) {
        Ok(host)
    } else {
        Err(not_like(HOST_PATTERN))
    }
}

fn serial(value: Given) -> Result<String, Mistake> {
    let serial = any_text(value)?.trim().to_owned();
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if (1..=32).contains(&serial.len()) && serial.chars().all(allowed) {
        Ok(serial)
    } else {
        Err(not_like(SERIAL_PATTERN))
    }
}

/// Kept as it was sent, spaces and all.
fn access_code(value: Given) -> Result<String, Mistake> {
    let code = any_text(value)?;
    let length = code.chars().count();
    if length < 1 {
        let message = format!("Value should have at least 1 item after validation, not {length}");
        return Err(("too_short", message));
    }
    if length > 64 {
        let message = format!("Value should have at most 64 items after validation, not {length}");
        return Err(("too_long", message));
    }
    Ok(code)
}

fn name(value: Given) -> Result<String, Mistake> {
    trimmed_text(1, 100)(value)
}

fn port(value: Given) -> Result<i64, Mistake> {
    number_between(1, 65535)(value)
}

async fn check_serial(
    database: &mut SqliteConnection,
    serial: &str,
    printer: Option<i64>,
) -> Result<(), Failure> {
    let other = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM printer WHERE serial = ?"#,
        serial
    )
    .fetch_optional(database)
    .await?;
    if other.is_some_and(|other| Some(other) != printer) {
        let why = "another printer has this serial";
        return Err(Failure::Refused(StatusCode::CONFLICT, why));
    }
    Ok(())
}

/// `POST /api/v1/printers`: add a printer, and connect to it. The first connection pins its
/// certificate.
pub async fn add_printer(
    State(app): State<App>,
    Sent {
        caller: Admin(caller),
        mut fields,
    }: Sent<Admin>,
) -> Result<(StatusCode, Json<PrinterOut>), Failure> {
    let name = fields.required("name", name);
    let host = fields.required("host", host);
    let port = fields.or_default("port", DEFAULT_PORT, port);
    let serial = fields.required("serial", serial);
    let code = fields.required("access_code", access_code);
    let (name, host, port, serial, code) =
        fields.finish(|| Some((name?, host?, port?, serial?, code?)))?;

    let key = SettingsKey::of(&app.settings)?;
    let mut database = app.database.write().await?;
    check_serial(&mut database, &serial, None).await?;
    let id = sqlx::query_scalar!(
        r#"INSERT INTO printer (name, host, port, serial) VALUES (?, ?, ?, ?)
           RETURNING id AS "id!""#,
        name,
        host,
        port,
        serial
    )
    .fetch_one(&mut *database)
    .await?;
    seal_access_code(&mut database, &key, id, &code).await?;
    database.commit().await?;
    eprintln!("rollcall: printer {id} added by user {}", who(&caller));
    app.printers.reload(&app, id).await;
    Ok((StatusCode::CREATED, Json(one(&app, id).await?)))
}

/// `PATCH /api/v1/printers/{id}`: change what is sent, and connect again. The pinned certificate
/// stays, so another certificate at a new address is refused like any other. Without an access
/// code, the saved one stays.
pub async fn edit_printer(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Admin(caller),
        mut fields,
    }: Sent<Admin>,
) -> Result<Json<PrinterOut>, Failure> {
    let id = fields.number_in_path("printer_id", &uri);
    let name = fields.optional("name", name);
    let host = fields.optional("host", host);
    let port = fields.optional("port", port);
    let serial = fields.optional("serial", serial);
    let code = fields.optional("access_code", access_code);
    let id = fields.finish(|| id)?;

    let key = SettingsKey::of(&app.settings)?;
    let mut database = app.database.write().await?;
    let saved = row(&mut database, id).await?;
    if let Some(serial) = &serial {
        check_serial(&mut database, serial, Some(id)).await?;
    }
    sqlx::query!(
        "UPDATE printer SET name = ?, host = ?, port = ?, serial = ? WHERE id = ?",
        name.unwrap_or(saved.name),
        host.unwrap_or(saved.host),
        port.unwrap_or(saved.port),
        serial.unwrap_or(saved.serial),
        id
    )
    .execute(&mut *database)
    .await?;
    if let Some(code) = code {
        seal_access_code(&mut database, &key, id, &code).await?;
    }
    database.commit().await?;
    eprintln!("rollcall: printer {id} changed by user {}", who(&caller));
    app.printers.reload(&app, id).await;
    Ok(Json(one(&app, id).await?))
}

/// `DELETE /api/v1/printers/{id}`: stop watching a printer, and forget it and its AMS slots. Its
/// print jobs and the events from its AMS stay.
pub async fn remove_printer(
    Admin(caller): Admin,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let id = id_in_path("printer_id", &uri)?;
    let mut database = app.database.write().await?;
    row(&mut database, id).await?;
    sqlx::query!("DELETE FROM printer_slot WHERE printer_id = ?", id)
        .execute(&mut *database)
        .await?;
    // Its mark as next to print goes with it, and its jobs keep its name.
    sqlx::query!("DELETE FROM printer WHERE id = ?", id)
        .execute(&mut *database)
        .await?;
    database.commit().await?;
    eprintln!("rollcall: printer {id} removed by user {}", who(&caller));
    app.printers.reload(&app, id).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct Tested {
    result: Check,
}

/// `POST /api/v1/printers/{id}/test`: connect once, with the saved values or those entered, and
/// say how it went. Nothing is saved.
pub async fn test_printer(
    State(app): State<App>,
    uri: Uri,
    Sent { mut fields, .. }: Sent<Admin>,
) -> Result<Json<Tested>, Failure> {
    let id = fields.of_path(number_before_last("printer_id", &uri));
    let host = fields.optional("host", host);
    let port = fields.optional("port", port);
    let code = fields.optional("access_code", access_code);
    let id = fields.finish(|| id)?;

    let mut database = app.database.connections().acquire().await?;
    let saved = row(&mut database, id).await?;
    drop(database);
    let key = SettingsKey::of(&app.settings)?;
    let code = code.or_else(|| open_access_code(&key, id, saved.access_code.as_deref()));
    let Some(access_code) = code else {
        let problem = "enter the access code".to_owned();
        return Err(Failure::InField("access_code", problem));
    };
    let printer = Printer {
        name: saved.name,
        host: host.unwrap_or(saved.host),
        port: u16::try_from(port.unwrap_or(saved.port)).unwrap_or(0),
        serial: saved.serial,
        access_code,
    };
    if !printer.is_valid() {
        return Err(Failure::broken(
            "a printer's test",
            "its saved values are not usable",
        ));
    }
    let result = check(&printer, saved.cert_sha256.as_deref()).await;
    Ok(Json(Tested { result }))
}

/// `POST /api/v1/printers/{id}/unpin`: forget the pinned certificate. The next connection pins the
/// one it finds.
pub async fn unpin(
    _: Admin,
    State(app): State<App>,
    uri: Uri,
) -> Result<Json<PrinterOut>, Failure> {
    let id = number_before_last("printer_id", &uri).map_err(refused)?;
    let forgotten = sqlx::query!("UPDATE printer SET cert_sha256 = NULL WHERE id = ?", id)
        .execute(app.database.connections())
        .await?;
    if forgotten.rows_affected() == 0 {
        return Err(NO_SUCH_PRINTER);
    }
    Ok(Json(one(&app, id).await?))
}

// --- What the printers do now ------------------------------------------------------------------

#[derive(Serialize)]
struct SlotInUse {
    ams_index: i64,
    tray_index: i64,
    /// What the AMS says is in it.
    color_rgba: Option<String>,
    /// The spool's product, when the AMS knows the spool.
    product_name: Option<String>,
}

#[derive(Serialize)]
struct CurrentJob {
    /// The print job that it is, to link it to a request. None until it is kept.
    id: Option<i64>,
    name: Option<String>,
    state: JobState,
    /// 0 to 100. None before the first layer.
    percent: Option<i64>,
    layer: Option<i64>,
    total_layers: Option<i64>,
    remaining_minutes: Option<i64>,
    slot: Option<SlotInUse>,
    request: Option<JobRequest>,
}

#[derive(Serialize)]
pub struct PrinterNow {
    id: i64,
    name: String,
    online: bool,
    last_report_at: Option<Time>,
    current_job: Option<CurrentJob>,
    next_to_print: Option<JobRequest>,
}

#[derive(Serialize)]
pub struct PrinterStatus {
    id: i64,
    name: String,
    connection: Connection,
    online: bool,
    last_report_at: Option<Time>,
    current_job: Option<CurrentJob>,
    slots: Vec<SlotOut>,
}

/// Each printer's job now, by printer, with the request that it belongs to.
async fn current_jobs_of(
    app: &App,
    database: &mut SqliteConnection,
    printers: &[i64],
) -> Result<HashMap<i64, CurrentJob>, Failure> {
    let mut live: HashMap<i64, (Job, Option<i64>)> = HashMap::new();
    for &printer in printers {
        let Some(job) = app.printers.job(printer) else {
            continue;
        };
        let recorded = recorded(database, printer, Some(&job)).await?;
        live.insert(printer, (job, recorded));
    }
    let recorded: Vec<i64> = live.values().filter_map(|(_, id)| *id).collect();
    let mut requests = requests_of_jobs(database, &recorded).await?;
    let mut current = HashMap::new();
    for (printer, (job, id)) in live {
        let Some(state) = job.state else { continue };
        let slot = match job.slot {
            Some(slot) => Some(slot_in_use(database, printer, slot).await?),
            None => None,
        };
        let request = id.and_then(|id| requests.remove(&id));
        current.insert(
            printer,
            CurrentJob {
                id,
                name: job.name,
                state,
                percent: job.percent,
                layer: job.layer,
                total_layers: job.total_layers,
                remaining_minutes: job.remaining_minutes,
                slot,
                request,
            },
        );
    }
    Ok(current)
}

async fn slot_in_use(
    database: &mut SqliteConnection,
    printer: i64,
    slot: Slot,
) -> Result<SlotInUse, Failure> {
    let loaded = sqlx::query!(
        r#"SELECT printer_slot.color_rgba, display_name AS "product_name?"
           FROM printer_slot
           LEFT JOIN spool ON spool.id = spool_id
           LEFT JOIN product ON product.id = spool.product_id
           WHERE printer_id = ? AND ams_index = ? AND tray_index = ?"#,
        printer,
        slot.unit,
        slot.tray
    )
    .fetch_optional(database)
    .await?;
    let (color_rgba, product_name) = loaded.map_or((None, None), |loaded| {
        (loaded.color_rgba, loaded.product_name)
    });
    Ok(SlotInUse {
        ams_index: slot.unit,
        tray_index: slot.tray,
        color_rgba,
        product_name,
    })
}

/// `GET /api/v1/printers/current-jobs`: the Printer page.
pub async fn current_jobs(
    _: Editor,
    State(app): State<App>,
) -> Result<Json<Vec<PrinterNow>>, Failure> {
    let mut database = app.database.connections().begin().await?;
    let rows = rows(&mut database, None).await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let mut current = current_jobs_of(&app, &mut database, &ids).await?;
    let mut marked = next_to_print_on(&mut database, &ids).await?;
    database.commit().await?;
    let now = app.now();
    let printers = rows.into_iter().map(|row| PrinterNow {
        online: is_online(&row, now),
        current_job: current.remove(&row.id),
        next_to_print: marked.remove(&row.id),
        id: row.id,
        name: row.name,
        last_report_at: row.last_report_at,
    });
    Ok(Json(printers.collect()))
}

/// `GET /api/v1/printers/status`: each printer by name, with its link, its job now and its AMS
/// slots with the spool in each.
pub async fn printer_status(
    _: Editor,
    State(app): State<App>,
) -> Result<Json<Vec<PrinterStatus>>, Failure> {
    status_of_printers(&app).await.map(Json)
}

/// For the route and the MCP tool.
pub async fn status_of_printers(app: &App) -> Result<Vec<PrinterStatus>, Failure> {
    let mut database = app.database.connections().begin().await?;
    let rows = rows(&mut database, None).await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let mut current = current_jobs_of(app, &mut database, &ids).await?;
    let mut slots = slots(&mut database, &ids).await?;
    database.commit().await?;
    let now = app.now();
    let printers = rows.into_iter().map(|row| PrinterStatus {
        connection: Connection::of(app.printers.status(row.id).as_ref()),
        online: is_online(&row, now),
        current_job: current.remove(&row.id),
        slots: slots.remove(&row.id).unwrap_or_default(),
        id: row.id,
        name: row.name,
        last_report_at: row.last_report_at,
    });
    Ok(printers.collect())
}
