//! What a scanner or a phone does with its own token, which counts only on the LAN: it reports
//! that it is online, gets what it needs to read tags, and unlinks itself.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::IntoResponse;
use serde::Serialize;

use super::stop_phone_notifications;
use crate::answers::Failure;
use crate::app::App;
use crate::app_settings::{SCANNERS, read_group};
use crate::callers::Scanner;
use crate::fields::text;
use crate::saved;
use crate::sent::Sent;
use crate::values::number_between;

const LONGEST_VERSION: usize = 32;
const LONGEST_QUEUE: i64 = 100_000;

pub async fn heartbeat(
    State(app): State<App>,
    Sent {
        caller: Scanner(device),
        mut fields,
    }: Sent<Scanner>,
) -> Result<StatusCode, Failure> {
    let version = fields.required("fw_version", text(1, LONGEST_VERSION));
    let queue = fields.required("queue_length", number_between(0, LONGEST_QUEUE));
    let (version, queue) = fields.finish(|| Some((version?, queue?)))?;
    let now = app.now().stored();
    sqlx::query!(
        "UPDATE device SET last_seen_at = ?, fw_version = ?, queue_length = ? WHERE id = ?",
        now,
        version,
        queue,
        device.id
    )
    .execute(app.database.connections())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Revoke the token that this is asked with, as the phone app does when it is unlinked.
pub async fn unlink(
    State(app): State<App>,
    Scanner(device): Scanner,
) -> Result<StatusCode, Failure> {
    let now = app.now().stored();
    let mut database = app.database.write().await?;
    sqlx::query!(
        "UPDATE device SET revoked_at = ? WHERE id = ?",
        now,
        device.id
    )
    .execute(&mut *database)
    .await?;
    stop_phone_notifications(&device.id, &mut database).await?;
    database.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What a device needs after it is paired. It holds secrets, so it has no `Debug`.
#[derive(Serialize)]
struct Provisioning {
    /// The tag key constant.
    kdf_salt: String,
    access: Option<AccessToken>,
    /// Whether it may record what happened to a spool, or only look spools up.
    records: bool,
    /// Whether it is a user's phone, which can get phone notifications.
    user_phone: bool,
    currency: String,
}

/// The service token with which the phone app gets through Cloudflare Access, away from home.
#[derive(Serialize)]
struct AccessToken {
    client_id: String,
    client_secret: String,
}

pub async fn get_provisioning(
    State(app): State<App>,
    Scanner(device): Scanner,
) -> Result<impl IntoResponse, Failure> {
    let mut saved = read_group(SCANNERS, &app.database, &app.settings).await?;
    let mut take = |key: &str| {
        let found = saved.iter_mut().find(|it| it.definition.key == key);
        found.and_then(|setting| setting.value.take())
    };
    let Some(kdf_salt) = take("bambu_kdf_salt") else {
        let why = "The key-derivation salt is not set on the server";
        return Err(Failure::Refused(StatusCode::SERVICE_UNAVAILABLE, why));
    };
    let access = take("cf_access_client_id").zip(take("cf_access_client_secret"));
    let set = Some(app.settings.currency.as_str());
    let currency = saved::text(app.database.connections(), "currency", set).await?;
    let provisioning = Provisioning {
        kdf_salt,
        access: access.map(|(client_id, client_secret)| AccessToken {
            client_id,
            client_secret,
        }),
        records: device.may_record,
        user_phone: device.user_id.is_some(),
        currency: currency.unwrap_or("USD".to_owned()),
    };
    // It isn't for any cache on the way.
    Ok(([(CACHE_CONTROL, "no-store")], Json(provisioning)))
}
