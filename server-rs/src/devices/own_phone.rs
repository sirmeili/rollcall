//! A user's own phone: they set it up after signing in at home, and away from home it reports
//! in through the session, which counts from anywhere (ADR-0006).

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode};
use sqlx::SqliteConnection;

use super::{NewDevice, read};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{SignedIn, User, new_device_token};
use crate::client::is_on_lan;
use crate::connections::Peer;
use crate::decoder::to_hex;
use crate::fields::{Mistake, text, trimmed_text};
use crate::hash::hash;
use crate::json::Json as Sending;
use crate::random;
use crate::sent::Sent;
use crate::values::not_like;

const LONGEST_NAME: usize = 60;
const LONGEST_VERSION: usize = 32;
/// Those that aren't revoked.
const MOST_PHONES: i64 = 5;

/// A phone's name: on one line, without the spaces around it.
fn phone_name(value: Sending) -> Result<String, Mistake> {
    let name = trimmed_text(1, LONGEST_NAME)(value)?;
    if name.bytes().any(|c| c.is_ascii_control()) {
        return Err(not_like(r"^[^\x00-\x1f\x7f]+$"));
    }
    Ok(name)
}

/// Set up the phone of the signed-in user. It scans only on the LAN, so this works only there
/// too.
pub async fn set_up_phone(
    State(app): State<App>,
    Extension(Peer(peer)): Extension<Peer>,
    headers: HeaderMap,
    Sent {
        caller: SignedIn(user),
        mut fields,
    }: Sent<SignedIn>,
) -> Result<(StatusCode, Json<NewDevice>), Failure> {
    let name = fields.required("name", phone_name);
    let name = fields.finish(|| name)?;
    if !is_on_lan(peer.ip(), &headers, &app.settings) {
        return Err(Failure::SetUpFromOutside);
    }

    let mut database = app.database.write().await?;
    let phones = sqlx::query_scalar!(
        "SELECT count(*) FROM device WHERE user_id = ? AND revoked_at IS NULL",
        user.id
    )
    .fetch_one(&mut *database)
    .await?;
    if phones >= MOST_PHONES {
        let why = "you already have 5 phones set up; unlink one first";
        return Err(Failure::Refused(StatusCode::CONFLICT, why));
    }
    let id = format!("phone-{}", to_hex(&random::bytes::<4>()?).to_lowercase());
    let token = new_device_token()?;
    let token_hash = hash(&token);
    let now = app.now();
    let stored = now.stored();
    sqlx::query!(
        "INSERT INTO device (id, name, token_hash, created_at, user_id) VALUES (?, ?, ?, ?, ?)",
        id,
        name,
        token_hash,
        stored,
        user.id
    )
    .execute(&mut *database)
    .await?;
    let about = read(&mut database, Some(&id), now).await?.pop();
    let about = about.ok_or(Failure::broken("a new phone", "it isn't there"))?;
    database.commit().await?;
    Ok((StatusCode::CREATED, Json(NewDevice { about, token })))
}

/// A phone away from home tells its version. It isn't on the LAN, so it isn't shown as online.
pub async fn phone_seen(
    State(app): State<App>,
    Path(phone): Path<String>,
    Sent {
        caller: SignedIn(user),
        mut fields,
    }: Sent<SignedIn>,
) -> Result<StatusCode, Failure> {
    let version = fields.required("app_version", text(1, LONGEST_VERSION));
    let version = fields.finish(|| version)?;
    let mut database = app.database.write().await?;
    must_be_own_phone(&phone, &user, &mut database).await?;
    sqlx::query!(
        "UPDATE device SET fw_version = ? WHERE id = ?",
        version,
        phone
    )
    .execute(&mut *database)
    .await?;
    database.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Refuse anything but a phone of this user that isn't revoked. Someone else's phone gets the
/// same answer as one that doesn't exist.
pub async fn must_be_own_phone(
    phone: &str,
    user: &User,
    database: &mut SqliteConnection,
) -> Result<(), Failure> {
    sqlx::query!(
        "SELECT id FROM device WHERE id = ? AND user_id = ? AND revoked_at IS NULL",
        phone,
        user.id
    )
    .fetch_optional(database)
    .await?
    .map(|_| ())
    .ok_or(Failure::NotFound("no such phone of yours"))
}
