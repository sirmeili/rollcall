//! Adding to the event log, and what follows from it (ADR-0001).
//!
//! An event is never changed or removed: undoing one adds another that says so. After each, the
//! spool's state and dates are worked out anew. A spool that is no longer in stock then lets go
//! of the grams held on it, and one that came into stock was perhaps on order.

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::SqliteConnection;
use time::Duration;
use uuid::Uuid;

use super::replay::{Action, Happened, Outcome, Projection, State, Step, replay};
use crate::answers::Failure;
use crate::callers::Caller;
use crate::holds;
use crate::python;
use crate::random;
use crate::shopping_list::arrivals;
use crate::stock::Change;
use crate::times::{Given, Time};

#[derive(Clone, Copy, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Source {
    Scanner,
    /// By hand, in the web app.
    Ui,
    /// By hand too: a script did what a person does there.
    MachineToken,
    /// A printer's AMS saw it (`printer/ams.rs`).
    Ams,
}

/// Who adds an event.
pub struct By {
    pub source: Source,
    pub device_id: Option<String>,
    pub user_id: Option<i64>,
    pub token_id: Option<i64>,
}

impl By {
    pub fn caller(caller: &Caller) -> Self {
        if let Caller::Scanner(device) = caller {
            return Self {
                source: Source::Scanner,
                device_id: Some(device.id.clone()),
                user_id: device.user_id,
                token_id: None,
            };
        }
        let token_id = caller.token_id();
        Self {
            source: token_id.map_or(Source::Ui, |_| Source::MachineToken),
            device_id: None,
            user_id: caller.user_id(),
            token_id,
        }
    }
}

/// Something that happened to a spool.
pub struct New {
    pub id: Uuid,
    pub action: Action,
    pub at: Given,
    pub payload: Value,
    /// A person should look at it, also if it fits.
    pub flag: bool,
}

impl New {
    /// An event with an ID that nothing has yet.
    pub fn of(action: Action, at: Given) -> Result<Self, Failure> {
        Ok(Self {
            id: new_id()?,
            action,
            at,
            payload: Value::Null,
            flag: false,
        })
    }
}

pub fn new_id() -> Result<Uuid, Failure> {
    let bytes = random::bytes()?;
    Ok(uuid::Builder::from_random_bytes(bytes).into_uuid())
}

/// What an added event did.
pub struct Appended {
    pub flagged: bool,
    pub step: Step,
    pub spool: Projection,
}

/// Add an event to a spool.
pub async fn append(
    change: &mut Change,
    spool: i64,
    by: &By,
    new: New,
) -> Result<Appended, Failure> {
    let before = state(change, spool).await?;
    let recorded_at = next_recorded_at(change, spool).await?.stored();
    let (mut times, mut events) = in_effect(change, spool).await?;
    // Of two at the same time, the one recorded first counts first.
    let place = times.partition_point(|time| *time <= new.at.time);
    times.insert(place, new.at.time);
    let by_hand = matches!(by.source, Source::Ui | Source::MachineToken);
    events.insert(
        place,
        Happened {
            action: new.action,
            at: new.at,
            by_hand,
        },
    );
    let (projection, steps) = replay(&events);
    let step = steps[place];
    let flagged = new.flag || step.outcome == Outcome::Flagged;

    let id = new.id.simple().to_string();
    let (occurred_at, payload) = (new.at.time.stored(), python::json(&new.payload));
    sqlx::query!(
        "INSERT INTO event (id, spool_id, type, source, device_id, user_id, machine_token_id,
                            occurred_at, recorded_at, flagged, payload_json)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        id,
        spool,
        new.action,
        by.source,
        by.device_id,
        by.user_id,
        by.token_id,
        occurred_at,
        recorded_at,
        flagged,
        payload
    )
    .execute(&mut **change)
    .await?;
    store(change, spool, &projection).await?;
    // Received, or opened by a scan or by hand without ever having been received: the spool is
    // full. One that the AMS sees first takes its grams left from the AMS's percent only.
    let opened_full = step.received_too && !matches!(by.source, Source::Ams);
    if step.outcome == Outcome::Applied && (new.action == Action::Received || opened_full) {
        sqlx::query!(
            "UPDATE spool SET grams_left_g = net_weight_g WHERE id = ?",
            spool
        )
        .execute(&mut **change)
        .await?;
    }
    if before.is_none() && projection.state.is_some_and(State::is_in_stock) {
        arrivals::arrived(change, spool, &id).await?;
    }
    after(change, spool, projection.state).await?;
    Ok(Appended {
        flagged,
        step,
        spool: projection,
    })
}

/// An event that was undone, and what the spool is without it.
pub struct Undone {
    pub spool: i64,
    pub projection: Projection,
}

/// Undo the event `target` by adding one with the ID `id`.
pub async fn undo(change: &mut Change, target: Uuid, id: Uuid, by: &By) -> Result<Undone, Failure> {
    let (written, target, id) = (
        target.to_string(),
        target.simple().to_string(),
        id.simple().to_string(),
    );
    let found = sqlx::query!(
        "SELECT spool_id, type AS kind, reverted_by FROM event WHERE id = ?",
        target
    )
    .fetch_one(&mut **change)
    .await?;
    let refused = |why| Err(Failure::Refused(StatusCode::CONFLICT, why));
    if found.kind == "revert" {
        return refused("an undo cannot itself be undone");
    }
    if found.reverted_by.is_some() {
        return refused("the event has already been undone");
    }
    let spool = found.spool_id;
    let recorded_at = next_recorded_at(change, spool).await?.stored();
    let now = change.now.stored();
    let payload = python::json(&json!({ "reverts": written }));
    sqlx::query!(
        "INSERT INTO event (id, spool_id, type, source, device_id, user_id, machine_token_id,
                            occurred_at, recorded_at, flagged, payload_json)
         VALUES (?, ?, 'revert', ?, ?, ?, ?, ?, ?, FALSE, ?)",
        id,
        spool,
        by.source,
        by.device_id,
        by.user_id,
        by.token_id,
        now,
        recorded_at,
        payload
    )
    .execute(&mut **change)
    .await?;
    sqlx::query!("UPDATE event SET reverted_by = ? WHERE id = ?", id, target)
        .execute(&mut **change)
        .await?;
    let (_, events) = in_effect(change, spool).await?;
    let (projection, _) = replay(&events);
    store(change, spool, &projection).await?;
    arrivals::undone(change, spool, &target).await?;
    after(change, spool, projection.state).await?;
    Ok(Undone { spool, projection })
}

async fn after(change: &mut Change, spool: i64, state: Option<State>) -> Result<(), Failure> {
    if !state.is_some_and(State::is_in_stock) {
        holds::release_gone(change, spool).await?;
    }
    change.stock_changed();
    Ok(())
}

async fn state(database: &mut SqliteConnection, spool: i64) -> Result<Option<State>, Failure> {
    let state = sqlx::query_scalar!(
        r#"SELECT state AS "state: State" FROM spool WHERE id = ?"#,
        spool
    )
    .fetch_one(database)
    .await?;
    Ok(state)
}

/// Now, but always after the spool's latest event, so that they keep their order.
async fn next_recorded_at(change: &mut Change, spool: i64) -> Result<Time, Failure> {
    let latest = sqlx::query_scalar!(
        r#"SELECT max(recorded_at) AS "latest: Time" FROM event WHERE spool_id = ?"#,
        spool
    )
    .fetch_one(&mut **change)
    .await?;
    let now = change.now;
    Ok(match latest {
        Some(latest) if now <= latest => latest.plus(Duration::microseconds(1)),
        _ => now,
    })
}

/// The spool's events that weren't undone, in the order in which they happened, and when.
async fn in_effect(
    database: &mut SqliteConnection,
    spool: i64,
) -> Result<(Vec<Time>, Vec<Happened>), Failure> {
    let rows = sqlx::query!(
        r#"SELECT type AS "action: Action", occurred_at AS "at: Time",
                  source IN ('ui', 'machine_token') AS "by_hand!: bool"
           FROM event WHERE spool_id = ? AND reverted_by IS NULL AND type <> 'revert'
           ORDER BY occurred_at, recorded_at"#,
        spool
    )
    .fetch_all(database)
    .await?;
    let times = rows.iter().map(|row| row.at).collect();
    let events = rows.into_iter().map(|row| Happened {
        action: row.action,
        at: row.at.into(),
        by_hand: row.by_hand,
    });
    Ok((times, events.collect()))
}

async fn store(
    database: &mut SqliteConnection,
    spool: i64,
    projection: &Projection,
) -> Result<(), Failure> {
    let stored = |at: Option<Given>| at.map(|at| at.time.stored());
    let (received_at, opened_at, emptied_at) = (
        stored(projection.received_at),
        stored(projection.opened_at),
        stored(projection.emptied_at),
    );
    sqlx::query!(
        "UPDATE spool SET state = ?, received_at = ?, opened_at = ?, emptied_at = ? WHERE id = ?",
        projection.state,
        received_at,
        opened_at,
        emptied_at,
        spool
    )
    .execute(database)
    .await?;
    Ok(())
}
