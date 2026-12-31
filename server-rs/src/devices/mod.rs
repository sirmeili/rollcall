//! `/api/v1/devices`: scanners and phones, which the database calls devices. An Admin adds and
//! revokes them (`admin.rs`), a signed-in user sets up their own phone (`own_phone.rs`), and
//! each reports in and gets what it needs with its own token (`with_token.rs`).

mod admin;
mod own_phone;
mod with_token;

use serde::Serialize;
use sqlx::SqliteConnection;
use time::Duration;

use crate::times::Time;

pub use admin::{add_device, delete_device, list_devices, revoke_device, rotate_token};
pub use own_phone::{must_be_own_phone, phone_seen, set_up_phone};
pub use with_token::{get_provisioning, heartbeat, unlink};

/// A scanner reports every 5 minutes, so one that is offline missed three.
const ONLINE_FOR: Duration = Duration::minutes(15);

#[derive(Serialize)]
pub struct Device {
    id: String,
    name: String,
    created_at: Time,
    last_seen_at: Option<Time>,
    /// The scanner's firmware, or the phone app.
    fw_version: Option<String>,
    /// How many scans waited to be sent when it last reported.
    queue_length: Option<i64>,
    online: bool,
    revoked: bool,
    /// The username of the user whose phone it is. None for one that everyone shares.
    owner: Option<String>,
    /// It is revoked, and no event names it.
    deletable: bool,
}

/// A device with the token that is shown once.
#[derive(Serialize)]
pub struct NewDevice {
    #[serde(flatten)]
    about: Device,
    token: String,
}

/// One device, or all of them.
async fn read(
    database: &mut SqliteConnection,
    only: Option<&str>,
    now: Time,
) -> Result<Vec<Device>, sqlx::Error> {
    let rows = sqlx::query!(
        r#"SELECT device.id, name, device.created_at AS "created_at: Time",
                  last_seen_at AS "last_seen_at: Time", fw_version, queue_length,
                  revoked_at IS NOT NULL AS "revoked!: bool", username AS "owner?",
                  EXISTS (SELECT 1 FROM event WHERE device_id = device.id) AS "has_history!: bool"
           FROM device LEFT JOIN user ON user.id = device.user_id
           WHERE ?1 IS NULL OR device.id = ?1
           ORDER BY device.id"#,
        only
    )
    .fetch_all(database)
    .await?;
    let shown = rows.into_iter().map(|row| {
        let seen_lately = |seen| now.since(seen) <= ONLINE_FOR;
        Device {
            online: !row.revoked && row.last_seen_at.is_some_and(seen_lately),
            deletable: row.revoked && !row.has_history,
            id: row.id,
            name: row.name,
            created_at: row.created_at,
            last_seen_at: row.last_seen_at,
            fw_version: row.fw_version,
            queue_length: row.queue_length,
            revoked: row.revoked,
            owner: row.owner,
        }
    });
    Ok(shown.collect())
}

/// Forget where a phone gets its phone notifications. It gets none, also not when it is given a
/// new token, until it registers again.
async fn stop_phone_notifications(
    id: &str,
    database: &mut SqliteConnection,
) -> Result<(), sqlx::Error> {
    sqlx::query!("DELETE FROM push_endpoint WHERE device_id = ?", id)
        .execute(database)
        .await
        .map(|_| ())
}
