//! A print request as it is stored.

use sqlx::SqliteConnection;

use super::access::may_see;
use super::status::{Priority, Status};
use crate::answers::Failure;
use crate::callers::Caller;
use crate::times::Time;

pub struct PrintRequest {
    pub id: i64,
    pub requester_id: i64,
    /// The requester's name.
    pub requester: String,
    pub title: String,
    pub notes: String,
    pub quantity: i64,
    /// A day, as `2026-12-04`.
    pub needed_by: Option<String>,
    pub priority: Priority,
    pub link: Option<String>,
    pub status: Status,
    /// The name of the model file on disk (`files.rs`).
    pub file_stored_name: Option<String>,
    /// The name it was uploaded with.
    pub file_name: Option<String>,
    pub file_size: Option<i64>,
    pub file_kind: Option<String>,
    /// JSON (`model_details.rs`).
    pub model_details: Option<String>,
    /// How many print jobs must finish before it is Done.
    pub job_count: i64,
    pub collection_id: Option<i64>,
    pub created_at: Time,
    pub updated_at: Time,
    /// Which try at printing it this is: 1, and one more each time it is printed again.
    pub attempt: i64,
}

impl PrintRequest {
    /// The request with this ID, if the caller may see it.
    pub async fn find(
        database: &mut SqliteConnection,
        caller: &Caller,
        id: i64,
    ) -> Result<Self, Failure> {
        let found = Self::read(database, id).await?;
        found
            .filter(|request| may_see(caller, request.requester_id))
            .ok_or(Failure::NotFound("no such request"))
    }

    /// The request with this ID, for what the server does by itself.
    pub async fn read(database: &mut SqliteConnection, id: i64) -> Result<Option<Self>, Failure> {
        let found = sqlx::query_as!(
            Self,
            r#"SELECT request.id AS "id!", requester_id, username AS requester, title, notes,
                      quantity, needed_by AS "needed_by: String",
                      priority AS "priority: Priority", link, status AS "status: Status",
                      file_stored_name, file_name, file_size, file_kind,
                      model_details AS "model_details: String", job_count, collection_id,
                      request.created_at AS "created_at: Time",
                      request.updated_at AS "updated_at: Time",
                      1 + (SELECT count(*) FROM request_history
                           WHERE request_id = request.id AND kind = 'status_changed'
                             AND from_value = 'failed'
                             AND to_value IN ('queued', 'waiting_on_filament'))
                          AS "attempt!: i64"
               FROM print_request AS request JOIN user ON user.id = requester_id
               WHERE request.id = ?"#,
            id
        )
        .fetch_optional(database)
        .await?;
        Ok(found)
    }
}

/// Say that a request was changed now.
pub async fn touch(
    database: &mut SqliteConnection,
    request: i64,
    now: Time,
) -> Result<(), Failure> {
    let now = now.stored();
    sqlx::query!(
        "UPDATE print_request SET updated_at = ? WHERE id = ?",
        now,
        request
    )
    .execute(database)
    .await?;
    Ok(())
}
