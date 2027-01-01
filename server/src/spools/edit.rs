//! What people change by hand: a spool's place, notes, price and grams, what happened to it, and
//! spools that have no tag to scan yet.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;
use time::Duration;
use uuid::Uuid;

use super::detail::{Detail, detail};
use super::{Spool, grams, read};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Editor, Role};
use crate::events::log::{Appended, By, New, append};
use crate::events::replay::{Action, Outcome};
use crate::events::{self, Event};
use crate::fields::choice;
use crate::query::number_before_last;
use crate::sent::Sent;
use crate::stock::Change;
use crate::times::{Given, Time};
use crate::values::{note, number, price, time};

const LONGEST_PLACE: usize = 100;
const LONGEST_NOTES: usize = 2000;
/// As many spools can be moved at once.
const MOST_SPOOLS: usize = 500;

/// A phone's clock may be this much ahead.
const AHEAD: Duration = Duration::minutes(5);

const NO_SPOOL: Failure = Failure::NotFound("no such spool");

/// Change what is sent, and leave the rest as it is. Only an Admin may change the grams.
pub async fn update_spool(
    State(app): State<App>,
    uri: Uri,
    Sent { caller, mut fields }: Sent<Editor>,
) -> Result<Json<Detail>, Failure> {
    let Editor(caller) = caller;
    let id = fields.number_in_path("spool_id", &uri);
    let sent = [
        "location",
        "notes",
        "net_weight_g",
        "grams_left_g",
        "spool_price_minor",
    ]
    .map(|name| fields.has(name));
    let [has_place, has_notes, has_weight, has_left, has_price] = sent;
    let place = fields.optional("location", note(LONGEST_PLACE)).flatten();
    let notes = fields.optional("notes", note(LONGEST_NOTES)).flatten();
    let weight = fields.optional("net_weight_g", number);
    let left = fields.optional("grams_left_g", number);
    let new_price = fields.optional("spool_price_minor", price);
    let id = fields.finish(|| id)?;

    if (has_weight || has_left) && !caller.is_admin() {
        let why = "only Admins can edit net weight and grams left";
        return Err(Failure::Refused(StatusCode::FORBIDDEN, why));
    }
    let mut change = Change::start(&app).await?;
    let spool = sqlx::query!(
        "SELECT net_weight_g, grams_left_g FROM spool WHERE id = ?",
        id
    )
    .fetch_optional(&mut *change)
    .await?
    .ok_or(NO_SPOOL)?;
    if has_weight || has_left {
        if has_left && left.is_none() {
            let problem = "Grams left can't be cleared.".to_owned();
            return Err(Failure::InField("grams_left_g", problem));
        }
        let weight = if has_weight {
            weight
        } else {
            spool.net_weight_g
        };
        let left = if has_left { left } else { spool.grams_left_g };
        grams::set(&mut change, id, weight, left).await?;
    }
    sqlx::query!(
        "UPDATE spool SET location = iif(?, ?, location), notes = iif(?, ?, notes),
             spool_price_minor = iif(?, ?, spool_price_minor) WHERE id = ?",
        has_place,
        place,
        has_notes,
        notes,
        has_price,
        new_price,
        id
    )
    .execute(&mut *change)
    .await?;
    let mut database = change.finish().await?;
    let spool = detail(&mut database, id, Role::Editor).await?;
    database.commit().await?;
    Ok(Json(spool))
}

/// Put several spools in one place. If one of them doesn't exist, none is moved.
pub async fn move_spools(
    State(app): State<App>,
    Sent { mut fields, .. }: Sent<Editor>,
) -> Result<Json<Vec<Spool>>, Failure> {
    let ids = fields.values("spool_ids", 1, MOST_SPOOLS, number);
    let place = fields.optional("location", note(LONGEST_PLACE)).flatten();
    let mut ids = fields.finish(|| ids)?;
    ids.sort_unstable();
    ids.dedup();

    let mut database = app.database.write().await?;
    let wanted = json!(ids).to_string();
    let known = sqlx::query_scalar!(
        r#"UPDATE spool SET location = ? WHERE id IN (SELECT value FROM json_each(?))
           RETURNING id AS "id!""#,
        place,
        wanted
    )
    .fetch_all(&mut *database)
    .await?;
    let missing = ids.iter().filter(|id| !known.contains(id));
    let missing: Vec<String> = missing.map(i64::to_string).collect();
    if !missing.is_empty() {
        let why = format!("no such spool: {}", missing.join(", "));
        return Err(Failure::RefusedWith(StatusCode::NOT_FOUND, why));
    }
    let spools = read(&mut database, &ids).await?;
    database.commit().await?;
    Ok(Json(spools))
}

/// What an action by hand did.
#[derive(Serialize)]
pub struct Done {
    outcome: Outcome,
    event: Event,
    spool: Detail,
}

/// Say what happened to a spool, as scanning its tag would.
pub async fn act_on_spool(
    State(app): State<App>,
    uri: Uri,
    Sent { caller, mut fields }: Sent<Editor>,
) -> Result<Json<Done>, Failure> {
    let id = fields.of_path(number_before_last("spool_id", &uri));
    let action = fields.required("action", choice);
    let at = fields.optional("occurred_at", time);
    let (id, action) = fields.finish(|| Some((id?, action?)))?;

    let mut change = Change::start(&app).await?;
    if !exists(&mut change, id).await? {
        return Err(NO_SPOOL);
    }
    let at = not_in_the_future(at, change.now)?;
    let (event, appended) = act(&mut change, id, action, at, &caller.0).await?;
    let mut database = change.finish().await?;
    let mut shown = events::read_one(&mut database, event).await?;
    shown.show_as_given(event, at);
    let spool = detail(&mut database, id, Role::Editor).await?;
    database.commit().await?;
    Ok(Json(Done {
        outcome: appended.step.outcome,
        event: shown,
        spool: spool.show_as_given(event, at),
    }))
}

/// Add a spool whose tag can't be scanned yet, as received. The first scan of a tag of this
/// product that nothing else has is taken to be its tag.
pub async fn add_spool(
    State(app): State<App>,
    Sent { caller, mut fields }: Sent<Editor>,
) -> Result<(StatusCode, Json<Detail>), Failure> {
    let product = fields.required("product_id", number);
    let at = fields.optional("received_at", time);
    let place = fields.optional("location", note(LONGEST_PLACE)).flatten();
    let notes = fields.optional("notes", note(LONGEST_NOTES)).flatten();
    let product = fields.finish(|| product)?;

    let mut change = Change::start(&app).await?;
    let known = sqlx::query_scalar!("SELECT id FROM product WHERE id = ?", product)
        .fetch_optional(&mut *change)
        .await?;
    if known.is_none() {
        return Err(Failure::NotFound("no such product"));
    }
    let at = not_in_the_future(at, change.now)?;
    let now = change.now.stored();
    let id = sqlx::query_scalar!(
        r#"INSERT INTO spool (product_id, location, notes, created_at) VALUES (?, ?, ?, ?)
           RETURNING id AS "id!""#,
        product,
        place,
        notes,
        now
    )
    .fetch_one(&mut *change)
    .await?;
    grams::give_weight(&mut change, id).await?;
    act(&mut change, id, Action::Received, at, &caller.0).await?;
    let mut database = change.finish().await?;
    let spool = detail(&mut database, id, Role::Editor).await?;
    database.commit().await?;
    Ok((StatusCode::CREATED, Json(spool)))
}

/// Record what a person says happened to a spool.
pub async fn act(
    change: &mut Change,
    spool: i64,
    action: Action,
    at: Given,
    caller: &Caller,
) -> Result<(Uuid, Appended), Failure> {
    let new = New::of(action, at)?;
    let id = new.id;
    let appended = append(change, spool, &By::caller(caller), new).await?;
    Ok((id, appended))
}

async fn exists(database: &mut SqliteConnection, spool: i64) -> Result<bool, Failure> {
    let found = sqlx::query_scalar!("SELECT id FROM spool WHERE id = ?", spool)
        .fetch_optional(database)
        .await?;
    Ok(found.is_some())
}

/// When it happened: now, unless a time was given.
fn not_in_the_future(at: Option<Given>, now: Time) -> Result<Given, Failure> {
    match at {
        None => Ok(now.into()),
        Some(at) if at.time > now.plus(AHEAD) => {
            let why = "time is in the future";
            Err(Failure::Refused(StatusCode::UNPROCESSABLE_ENTITY, why))
        }
        Some(at) => Ok(at),
    }
}
