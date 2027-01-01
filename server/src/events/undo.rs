//! `POST /api/v1/events/{event_id}/revert`: undo what happened to a spool.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use serde::Serialize;
use uuid::Uuid;

use super::log::{By, new_id, undo};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, EditorOrScanner};
use crate::query::{refused, uuid_before_last};
use crate::scans::{ShownSpool, VIEW_ONLY};
use crate::stock::Change;

#[derive(Serialize)]
pub struct Undone {
    revert_event_id: Uuid,
    reverted_event_id: Uuid,
    spool: ShownSpool,
}

/// An Editor may undo any event, and a scanner only its own.
pub async fn undo_event(
    EditorOrScanner(caller): EditorOrScanner,
    State(app): State<App>,
    uri: Uri,
) -> Result<Json<Undone>, Failure> {
    let target = uuid_before_last("event_id", &uri).map_err(refused)?;

    let mut change = Change::start(&app).await?;
    let id = target.simple().to_string();
    let event = sqlx::query!("SELECT device_id FROM event WHERE id = ?", id)
        .fetch_optional(&mut *change)
        .await?
        .ok_or(Failure::NotFound("no such event"))?;
    if let Caller::Scanner(device) = &caller {
        let may_not = |why| Err(Failure::Refused(StatusCode::FORBIDDEN, why));
        if event.device_id.as_ref() != Some(&device.id) {
            return may_not("a scanner can only undo its own events");
        }
        if !device.may_record {
            return may_not(VIEW_ONLY);
        }
    }
    let revert = new_id()?;
    let undone = undo(&mut change, target, revert, &By::caller(&caller)).await?;
    let mut database = change.finish().await?;
    let spool = ShownSpool::read(&mut database, undone.spool, &undone.projection).await?;
    database.commit().await?;
    Ok(Json(Undone {
        revert_event_id: revert,
        reverted_event_id: target,
        spool,
    }))
}
