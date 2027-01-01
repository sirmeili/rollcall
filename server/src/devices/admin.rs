//! What an Admin does with scanners and phones: adding one, giving it a new token, revoking it,
//! and deleting it. A token is shown once, and only its hash is stored.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use sqlx::SqliteConnection;

use super::{Device, NewDevice, read, stop_phone_notifications};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Admin, new_device_token};
use crate::fields::text;
use crate::hash::hash;
use crate::sent::Sent;
use crate::times::Time;
use crate::values::device_id;

const LONGEST_NAME: usize = 100;

fn no_such_device() -> Failure {
    Failure::NotFound("no such device")
}

async fn find(id: &str, database: &mut SqliteConnection, now: Time) -> Result<Device, Failure> {
    let found = read(database, Some(id), now).await?.pop();
    found.ok_or_else(no_such_device)
}

pub async fn list_devices(_: Admin, State(app): State<App>) -> Result<Json<Vec<Device>>, Failure> {
    let mut database = app.database.connections().acquire().await?;
    Ok(Json(read(&mut database, None, app.now()).await?))
}

pub async fn add_device(
    State(app): State<App>,
    Sent { mut fields, .. }: Sent<Admin>,
) -> Result<(StatusCode, Json<NewDevice>), Failure> {
    let id = fields.required("id", device_id);
    let name = fields.required("name", text(1, LONGEST_NAME));
    let (id, name) = fields.finish(|| Some((id?, name?)))?;

    let token = new_device_token()?;
    let token_hash = hash(&token);
    let now = app.now();
    let stored = now.stored();
    let mut database = app.database.write().await?;
    let added = sqlx::query!(
        "INSERT INTO device (id, name, token_hash, created_at) VALUES (?, ?, ?, ?)
         ON CONFLICT (id) DO NOTHING",
        id,
        name,
        token_hash,
        stored
    )
    .execute(&mut *database)
    .await?;
    if added.rows_affected() == 0 {
        let why = "a device with this id already exists";
        return Err(Failure::Refused(StatusCode::CONFLICT, why));
    }
    let about = find(&id, &mut database, now).await?;
    database.commit().await?;
    Ok((StatusCode::CREATED, Json(NewDevice { about, token })))
}

/// Revoke a device's token. It stays listed, and a new token makes it work again. Doing it
/// again changes nothing.
pub async fn revoke_device(
    _: Admin,
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<StatusCode, Failure> {
    let now = app.now();
    let mut database = app.database.write().await?;
    if !find(&id, &mut database, now).await?.revoked {
        let now = now.stored();
        sqlx::query!("UPDATE device SET revoked_at = ? WHERE id = ?", now, id)
            .execute(&mut *database)
            .await?;
        stop_phone_notifications(&id, &mut database).await?;
        database.commit().await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Delete a device that is revoked and did nothing: the events name the one they came from.
pub async fn delete_device(
    _: Admin,
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<StatusCode, Failure> {
    let mut database = app.database.write().await?;
    let device = find(&id, &mut database, app.now()).await?;
    if !device.deletable {
        let why = if device.revoked {
            "this device has scan history, so it stays listed"
        } else {
            "this device is active; revoke it first, then delete it"
        };
        return Err(Failure::Refused(StatusCode::CONFLICT, why));
    }
    stop_phone_notifications(&id, &mut database).await?;
    sqlx::query!("DELETE FROM device WHERE id = ?", id)
        .execute(&mut *database)
        .await?;
    database.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Give a device a new token. The old one stops working, and a revoked device works again.
pub async fn rotate_token(
    _: Admin,
    State(app): State<App>,
    Path(id): Path<String>,
) -> Result<Json<NewDevice>, Failure> {
    let token = new_device_token()?;
    let token_hash = hash(&token);
    let mut database = app.database.write().await?;
    sqlx::query!(
        "UPDATE device SET token_hash = ?, revoked_at = NULL WHERE id = ?",
        token_hash,
        id
    )
    .execute(&mut *database)
    .await?;
    let about = find(&id, &mut database, app.now()).await?;
    database.commit().await?;
    Ok(Json(NewDevice { about, token }))
}
