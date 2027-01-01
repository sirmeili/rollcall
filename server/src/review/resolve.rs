//! Dealing with what `GET /api/v1/review` shows: accepting it, dismissing it, and bringing it back.
//! What is wrong is undone with `POST /api/v1/events/{event_id}/revert`.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use sqlx::SqliteConnection;
use time::Duration;
use uuid::Uuid;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Editor};
use crate::events::replay::Action;
use crate::events::{self, Event};
use crate::query::{number_before_last, part_of_path, refused, uuid_before_last};
use crate::sent::Sent;
use crate::shopping_list::duplicates;
use crate::spaces::without_spaces;
use crate::spools::{act, grams};
use crate::stock::Change;
use crate::times::Time;
use crate::values::{number, price};

/// A spool accepted as new was received this long before the AMS saw it.
const BEFORE_THE_AMS: Duration = Duration::seconds(1);

fn conflict(why: &'static str) -> Failure {
    Failure::Refused(StatusCode::CONFLICT, why)
}

// --- Flagged events -----------------------------------------------------------------------------

/// What is asked of a flagged event.
struct Flagged {
    is_flagged: bool,
    is_undone: bool,
}

async fn flagged(database: &mut SqliteConnection, id: Uuid) -> Result<Flagged, Failure> {
    let id = id.simple().to_string();
    let event = sqlx::query!(
        r#"SELECT flagged AS "flagged: bool", reverted_by FROM event WHERE id = ?"#,
        id
    )
    .fetch_optional(database)
    .await?
    .ok_or(Failure::NotFound("no such event"))?;
    Ok(Flagged {
        is_flagged: event.flagged,
        is_undone: event.reverted_by.is_some(),
    })
}

/// The event is right after all.
pub async fn accept_event(
    Editor(caller): Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<Json<Event>, Failure> {
    let id = uuid_before_last("event_id", &uri).map_err(refused)?;
    let mut change = Change::start(&app).await?;
    let event = flagged(&mut change, id).await?;
    accept(&mut change, id, &event, &caller).await?;
    answer(change, id).await
}

async fn accept(
    change: &mut Change,
    id: Uuid,
    event: &Flagged,
    caller: &Caller,
) -> Result<(), Failure> {
    if !event.is_flagged {
        return Err(conflict("only flagged events can be accepted"));
    }
    if event.is_undone {
        return Err(conflict("the event has been undone"));
    }
    let id = id.simple().to_string();
    let (user, token, now) = (caller.user_id(), caller.token_id(), change.now.stored());
    // Whoever accepted it first stays named.
    sqlx::query!(
        "UPDATE event SET reviewed_at = ?, reviewed_by = ?, reviewed_by_token_id = ?
         WHERE id = ? AND reviewed_at IS NULL",
        now,
        user,
        token,
        id
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// Look at an accepted event again.
pub async fn unaccept_event(
    _: Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<Json<Event>, Failure> {
    let id = uuid_before_last("event_id", &uri).map_err(refused)?;
    let mut change = Change::start(&app).await?;
    let event = flagged(&mut change, id).await?;
    if !event.is_flagged {
        return Err(conflict("only flagged events can be brought back"));
    }
    if event.is_undone {
        return Err(conflict("the event has been undone"));
    }
    let stored_id = id.simple().to_string();
    sqlx::query!(
        "UPDATE event SET reviewed_at = NULL, reviewed_by = NULL, reviewed_by_token_id = NULL
         WHERE id = ?",
        stored_id
    )
    .execute(&mut *change)
    .await?;
    answer(change, id).await
}

/// The AMS saw a spool first, that was new and full. So it was received just before that, and
/// what is left follows from the percentage that the AMS gave. Answers with the event that
/// received it: undoing that leaves the spool as if it had only been accepted.
pub async fn accept_event_as_new(
    State(app): State<App>,
    uri: Uri,
    Sent { caller, mut fields }: Sent<Editor>,
) -> Result<Json<Event>, Failure> {
    let Editor(caller) = caller;
    let id = fields.of_path(uuid_before_last("event_id", &uri));
    let new_price = fields.optional("spool_price_minor", price);
    let id = fields.finish(|| id)?;

    let mut change = Change::start(&app).await?;
    let event = flagged(&mut change, id).await?;
    if !events::read_one(&mut change, id).await?.can_accept_as_new {
        return Err(conflict(
            "only an AMS Opened on a spool the AMS saw first can be accepted as new",
        ));
    }
    let stored_id = id.simple().to_string();
    let opened = sqlx::query!(
        r#"SELECT spool_id, occurred_at AS "at: Time" FROM event WHERE id = ?"#,
        stored_id
    )
    .fetch_one(&mut *change)
    .await?;
    let (spool, at) = (opened.spool_id, opened.at.plus(-BEFORE_THE_AMS));
    let (received, _) = act(&mut change, spool, Action::Received, at.into(), &caller).await?;
    grams::set_from_percentage(&mut change, spool).await?;
    accept(&mut change, id, &event, &caller).await?;
    if new_price.is_some() {
        sqlx::query!(
            "UPDATE spool SET spool_price_minor = ? WHERE id = ?",
            new_price,
            spool
        )
        .execute(&mut *change)
        .await?;
    }
    answer(change, received).await
}

async fn answer(change: Change, event: Uuid) -> Result<Json<Event>, Failure> {
    let mut database = change.finish().await?;
    let event = events::read_one(&mut database, event).await?;
    database.commit().await?;
    Ok(Json(event))
}

// --- Tags that belong to no spool ---------------------------------------------------------------

pub async fn dismiss_tag(
    _: Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let mut change = Change::start(&app).await?;
    let tag = unidentified(&mut change, &uri).await?;
    let now = change.now.stored();
    sqlx::query!(
        "UPDATE tag SET dismissed_at = coalesce(dismissed_at, ?) WHERE id = ?",
        now,
        tag
    )
    .execute(&mut *change)
    .await?;
    done(change).await
}

pub async fn restore_tag(
    _: Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let mut change = Change::start(&app).await?;
    let tag = unidentified(&mut change, &uri).await?;
    sqlx::query!("UPDATE tag SET dismissed_at = NULL WHERE id = ?", tag)
        .execute(&mut *change)
        .await?;
    done(change).await
}

/// The database's ID of the tag in the path.
async fn unidentified(database: &mut SqliteConnection, uri: &Uri) -> Result<i64, Failure> {
    let uid = without_spaces(&part_of_path(uri, 1)).to_uppercase();
    let tag = sqlx::query!("SELECT id, spool_id FROM tag WHERE uid = ?", uid)
        .fetch_optional(database)
        .await?
        .ok_or(Failure::NotFound("no such tag"))?;
    if tag.spool_id.is_some() {
        let why = "the tag belongs to a spool, so it is not unidentified";
        return Err(conflict(why));
    }
    Ok(tag.id)
}

// --- Spools that are likely empty ---------------------------------------------------------------

pub async fn dismiss_likely_empty(
    _: Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let id = number_before_last("spool_id", &uri).map_err(refused)?;
    let mut change = Change::start(&app).await?;
    let spool = likely_empty(&mut change, id).await?;
    if spool.dismissed {
        return done(change).await;
    }
    if !spool.is_likely {
        return Err(conflict("the spool is not likely empty"));
    }
    let now = change.now.stored();
    sqlx::query!(
        "UPDATE spool SET likely_empty_dismissed_at = ? WHERE id = ?",
        now,
        id
    )
    .execute(&mut *change)
    .await?;
    done(change).await
}

pub async fn restore_likely_empty(
    _: Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let id = number_before_last("spool_id", &uri).map_err(refused)?;
    let mut change = Change::start(&app).await?;
    if !likely_empty(&mut change, id).await?.dismissed {
        return Err(conflict("the suggestion was not dismissed"));
    }
    sqlx::query!(
        "UPDATE spool SET likely_empty_dismissed_at = NULL WHERE id = ?",
        id
    )
    .execute(&mut *change)
    .await?;
    done(change).await
}

struct LikelyEmpty {
    is_likely: bool,
    dismissed: bool,
}

async fn likely_empty(database: &mut SqliteConnection, spool: i64) -> Result<LikelyEmpty, Failure> {
    let spool = sqlx::query_as!(
        LikelyEmpty,
        r#"SELECT coalesce(state = 'open' AND remaining_pct = 0, FALSE) AS "is_likely!: bool",
                  likely_empty_dismissed_at IS NOT NULL AS "dismissed!: bool"
           FROM spool WHERE id = ?"#,
        spool
    )
    .fetch_optional(database)
    .await?;
    spool.ok_or(Failure::NotFound("no such spool"))
}

// --- Possible duplicates ------------------------------------------------------------------------

pub async fn merge_duplicate(
    State(app): State<App>,
    uri: Uri,
    Sent { caller, mut fields }: Sent<Editor>,
) -> Result<StatusCode, Failure> {
    let id = fields.of_path(number_before_last("duplicate_id", &uri));
    let candidate = fields.required("candidate_id", number);
    let (id, candidate) = fields.finish(|| Some((id?, candidate?)))?;
    let mut change = Change::start(&app).await?;
    duplicates::same_product(&mut change, id, candidate, &caller.0).await?;
    done(change).await
}

pub async fn keep_duplicate_separate(
    Editor(caller): Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let id = number_before_last("duplicate_id", &uri).map_err(refused)?;
    let mut change = Change::start(&app).await?;
    duplicates::keep_separate(&mut change, id, &caller).await?;
    done(change).await
}

pub async fn restore_duplicate(
    _: Editor,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let id = number_before_last("duplicate_id", &uri).map_err(refused)?;
    let mut change = Change::start(&app).await?;
    duplicates::bring_back(&mut change, id).await?;
    done(change).await
}

/// The answer of a change that has nothing to show.
async fn done(change: Change) -> Result<StatusCode, Failure> {
    change.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
