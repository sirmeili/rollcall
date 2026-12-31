//! What happened to the spools, and `GET /api/v1/events`: all of it, newest first, a page at a
//! time. What adds to them is in `log.rs`.

pub mod log;
pub mod replay;
mod rows;
mod undo;

use axum::Json;
use axum::extract::{RawQuery, State};
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::answers::Failure;
use crate::app::App;
use crate::callers::Viewer;
use crate::pages::{Page, Wanted};
use crate::query::Query;

pub use rows::Event;
pub use undo::undo_event;

const SOURCES: [&str; 4] = ["scanner", "ui", "ams", "machine_token"];

pub async fn list_events(
    _: Viewer,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Page<Event>>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let spool = query.number("spool_id");
    let source = query.optional_choice("source", &SOURCES);
    let wanted = Wanted::read(&mut query);
    query.check()?;

    // One transaction, so every query sees the same events.
    let mut database = app.database.connections().begin().await?;
    let total = sqlx::query_scalar!(
        "SELECT count(*) FROM event
         WHERE (?1 IS NULL OR spool_id = ?1) AND (?2 IS NULL OR source = ?2)",
        spool,
        source
    )
    .fetch_one(&mut *database)
    .await?;
    let ids = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM event
           WHERE (?1 IS NULL OR spool_id = ?1) AND (?2 IS NULL OR source = ?2)
           ORDER BY recorded_at DESC, id LIMIT ?3 OFFSET ?4"#,
        spool,
        source,
        wanted.limit,
        wanted.offset
    )
    .fetch_all(&mut *database)
    .await?;
    let events = rows::read(&mut database, &ids).await?;
    database.commit().await?;
    Ok(Json(wanted.page(events, total)))
}

/// All of a spool's events, newest first.
pub async fn of_spool(database: &mut SqliteConnection, spool: i64) -> Result<Vec<Event>, Failure> {
    let ids = sqlx::query_scalar!(r#"SELECT id AS "id!" FROM event WHERE spool_id = ?"#, spool)
        .fetch_all(&mut *database)
        .await?;
    rows::read(database, &ids).await
}

/// The flagged events that a person should look at, newest first: those that are still in effect,
/// and that nobody has accepted.
pub async fn to_review(database: &mut SqliteConnection) -> Result<Vec<Event>, Failure> {
    let ids = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM event
           WHERE flagged AND reverted_by IS NULL AND reviewed_at IS NULL AND type <> 'revert'"#
    )
    .fetch_all(&mut *database)
    .await?;
    rows::read(database, &ids).await
}

pub async fn read_one(database: &mut SqliteConnection, id: Uuid) -> Result<Event, Failure> {
    let id = id.simple().to_string();
    let event = rows::read(database, &[id]).await?.pop();
    event.ok_or(Failure::NotFound("no such event"))
}
