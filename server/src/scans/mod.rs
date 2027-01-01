//! `POST /api/v1/scans`: a phone or a handheld scanner read a tag.
//!
//! A lookup says what is known about the spool. The other actions record something about it, and
//! make whatever isn't there yet: the product, the spool and the tag.
//!
//! A phone that got no answer sends the same scan again, perhaps days later. Each has an ID, and
//! the answer is stored with its event, so the same scan is answered in the same way and records
//! nothing twice.
//!
//! What is on a tag, and its UID, are never written to the log.

mod answer;
mod tag;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Device, Scanner};
use crate::decoder::{TagRecord, decode};
use crate::events::log::{Appended, By, New, append};
use crate::events::replay::{Action, Outcome};
use crate::fields::{Choice, Fields, choice, flag, text};
use crate::python;
use crate::saved;
use crate::sent::Sent;
use crate::spools::grams;
use crate::stock::Change;
use crate::times::Given;
use crate::values::{device_id, hex_digits, price, time, uuid};
use answer::{Answer, Feedback, OnOrder, ShownProduct};

pub use answer::ShownSpool;

/// Unless another is set, in the app or the environment.
const SIMILARITY_CUTOFF: f64 = 10.0;

/// Why a Viewer's phone may not record or undo anything.
pub const VIEW_ONLY: &str = "this phone's account can look spools up but not record them";

const MOST_BLOCKS: usize = 48;
const LONGEST_VERSION: usize = 32;

/// What is asked for.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Asked {
    Received,
    Opened,
    Empty,
    Lookup,
}

impl Choice for Asked {
    const NAMES: &'static str = "'received', 'opened', 'empty' or 'lookup'";
}

impl Asked {
    /// None: only look the spool up.
    fn action(self) -> Option<Action> {
        match self {
            Self::Received => Some(Action::Received),
            Self::Opened => Some(Action::Opened),
            Self::Empty => Some(Action::Empty),
            Self::Lookup => None,
        }
    }
}

struct Scan {
    event_id: Uuid,
    device_id: String,
    asked: Asked,
    /// In upper case, as the blocks are.
    tag_uid: String,
    blocks: Vec<String>,
    read_ok: bool,
    /// When it was scanned, if it waited to be sent.
    at: Option<Given>,
    version: Option<String>,
    /// What the spool cost, if this scan receives it.
    price: Option<i64>,
}

impl Scan {
    fn read(mut fields: Fields) -> Result<Self, Failure> {
        let event_id = fields.required("event_id", uuid);
        let device_id = fields.required("device_id", device_id);
        let asked = fields.required("action", choice);
        let tag_uid = fields.required("tag_uid", hex_digits(8));
        let blocks = fields.values("blocks", 0, MOST_BLOCKS, hex_digits(32));
        let read_ok = fields.required("read_ok", flag);
        let at = fields.optional("scanned_at", time);
        let version = fields.optional("fw_version", text(0, LONGEST_VERSION));
        let price = fields.optional("price_minor", price);
        fields.finish(|| {
            Some(Self {
                event_id: event_id?,
                device_id: device_id?,
                asked: asked?,
                tag_uid: tag_uid?,
                blocks: blocks?,
                read_ok: read_ok?,
                at,
                version,
                price,
            })
        })
    }

    /// What the tag says. None if it couldn't be read, or the UID that the scanner gives isn't
    /// the one on the tag, so the rest can't be trusted either.
    fn decoded(&self) -> Option<TagRecord> {
        let tag = decode(&self.blocks).ok().filter(|_| self.read_ok)?;
        (tag.tag_uid == self.tag_uid).then_some(tag)
    }
}

pub async fn add_scan(
    State(app): State<App>,
    Sent { caller, fields }: Sent<Scanner>,
) -> Result<Response, Failure> {
    let Scanner(device) = caller;
    let scan = Scan::read(fields)?;
    let may_not = |why| Err(Failure::Refused(StatusCode::FORBIDDEN, why));
    if scan.device_id != device.id {
        return may_not("device_id does not match the token");
    }
    let action = scan.asked.action();
    if action.is_some() && !device.may_record {
        return may_not(VIEW_ONLY);
    }
    // Before it is this request's turn to write.
    let tag = scan.decoded();
    let cutoff = similarity_cutoff(&app).await?;

    let mut change = Change::start(&app).await?;
    saw(&mut change, &device, scan.version.as_deref()).await?;
    if action.is_some()
        && let Some(stored) = answered_before(&mut change, &scan, &device).await?
    {
        change.commit().await?;
        return Ok(Json(answer::again(&stored)?).into_response());
    }
    let answer = match (tag, action) {
        (None, _) => {
            let blocks = Some(&scan.blocks[..]).filter(|blocks| scan.read_ok && !blocks.is_empty());
            tag::keep_unread(&mut change, &scan.tag_uid, blocks).await?;
            Answer::unreadable()
        }
        (Some(tag), None) => look_up(&mut change, &tag, device.may_record).await?,
        (Some(tag), Some(action)) => {
            record(&mut change, &scan, &tag, action, device, cutoff).await?
        }
    };
    change.commit().await?;
    Ok(Json(answer).into_response())
}

/// Largest ΔE at which two colors may be the same (`colors.rs`), as set in the app.
async fn similarity_cutoff(app: &App) -> Result<f64, Failure> {
    let set = app.settings.starting.get("similarity_cutoff");
    let cutoff = saved::text(app.database.connections(), "similarity_cutoff", set).await?;
    let cutoff = cutoff.and_then(|cutoff| cutoff.trim().parse().ok());
    Ok(cutoff.unwrap_or(SIMILARITY_CUTOFF))
}

/// The Devices page shows when each was last seen, and its version.
async fn saw(change: &mut Change, device: &Device, version: Option<&str>) -> Result<(), Failure> {
    let now = change.now.stored();
    let version = version.filter(|version| !version.is_empty());
    sqlx::query!(
        "UPDATE device SET last_seen_at = ?, fw_version = coalesce(?, fw_version) WHERE id = ?",
        now,
        version,
        device.id
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// The answer that the same scan got, if it came before.
async fn answered_before(
    database: &mut SqliteConnection,
    scan: &Scan,
    device: &Device,
) -> Result<Option<String>, Failure> {
    let id = scan.event_id.simple().to_string();
    let event = sqlx::query!(
        r#"SELECT device_id, result_json AS "answer: String" FROM event WHERE id = ?"#,
        id
    )
    .fetch_optional(database)
    .await?;
    let Some(event) = event else { return Ok(None) };
    match event.answer {
        Some(answer) if event.device_id.as_ref() == Some(&device.id) => Ok(Some(answer)),
        // Another event has this ID.
        _ => {
            let why = "event_id is already in use";
            Err(Failure::Refused(StatusCode::CONFLICT, why))
        }
    }
}

async fn look_up(
    database: &mut SqliteConnection,
    tag: &TagRecord,
    may_record: bool,
) -> Result<Answer, Failure> {
    let found = tag::find_spool(database, tag).await?;
    let product = tag::find_product(database, tag, found.map(|(_, product)| product)).await?;
    let placeholder = match (found, product) {
        (None, Some(product)) => tag::oldest_placeholder(database, product).await?,
        _ => None,
    };
    let spool = match found.map(|(spool, _)| spool).or(placeholder) {
        Some(spool) => Some(ShownSpool::read_stored(database, spool).await?),
        None => None,
    };
    let product = match product {
        Some(product) => ShownProduct::read(database, product).await?,
        None => ShownProduct::to_be_made(tag),
    };
    let mut answer = Answer::of(Feedback::Ok, product, spool);
    answer.placeholder = placeholder.is_some();
    Ok(if may_record {
        answer
    } else {
        answer.view_only()
    })
}

async fn record(
    change: &mut Change,
    scan: &Scan,
    tag: &TagRecord,
    action: Action,
    device: Device,
    cutoff: f64,
) -> Result<Answer, Failure> {
    let found = tag::find_spool(change, tag).await?;
    let product = tag::find_product(change, tag, found.map(|(_, product)| product)).await?;
    let placeholder = match (found, product) {
        (None, Some(product)) => tag::oldest_placeholder(change, product).await?,
        _ => None,
    };
    let product = tag::product_for(change, tag, product, cutoff).await?;
    let spool = tag::spool_for(change, tag, found, placeholder, product).await?;
    tag::keep(change, tag, &scan.blocks, spool).await?;
    grams::give_weight(change, spool).await?;

    // Nobody said that this tag is the placeholder's, so a person looks at it.
    let linked = placeholder.is_some();
    let new = New {
        id: scan.event_id,
        action,
        at: scan.at.unwrap_or(change.now.into()),
        payload: serde_json::json!({ "tag_uid": scan.tag_uid, "linked_placeholder": linked }),
        flag: linked,
    };
    let by = By::caller(&Caller::Scanner(device));
    let done = append(change, spool, &by, new).await?;
    let receives = done.step.received_too
        || (action == Action::Received && done.step.outcome == Outcome::Applied);
    if receives && scan.price.is_some() {
        sqlx::query!(
            "UPDATE spool SET spool_price_minor = ? WHERE id = ?",
            scan.price,
            spool
        )
        .execute(&mut **change)
        .await?;
    }

    let shown = ShownSpool::read(change, spool, &done.spool).await?;
    let product = ShownProduct::read(change, product).await?;
    let mut answer = Answer::of(feedback(&done), product, Some(shown));
    let id = scan.event_id.simple().to_string();
    answer.event_id = Some(scan.event_id);
    answer.on_order = still_on_order(change, spool, &id).await?;
    let stored = serde_json::to_value(&answer)
        .map_err(|error| Failure::broken("the answer to a scan", error))?;
    let stored = python::json(&stored);
    sqlx::query!("UPDATE event SET result_json = ? WHERE id = ?", stored, id)
        .execute(&mut **change)
        .await?;
    Ok(answer)
}

fn feedback(done: &Appended) -> Feedback {
    if done.flagged {
        Feedback::Flagged
    } else if done.step.outcome == Outcome::AlreadyInState {
        Feedback::AlreadyInState
    } else if done.step.received_too {
        Feedback::OkCreated
    } else {
        Feedback::Ok
    }
}

/// How many of the product are still on order, if this event took one off.
async fn still_on_order(
    database: &mut SqliteConnection,
    spool: i64,
    event: &str,
) -> Result<Option<OnOrder>, Failure> {
    let on_order = sqlx::query_scalar!(
        r#"SELECT coalesce(on_order, 0) AS "on_order!: i64"
           FROM spool
           LEFT JOIN shopping_list_item ON shopping_list_item.product_id = spool.product_id
           WHERE spool.id = ? AND arrival_event_id = ?"#,
        spool,
        event
    )
    .fetch_optional(database)
    .await?;
    Ok(on_order.map(|still_on_order| OnOrder { still_on_order }))
}
