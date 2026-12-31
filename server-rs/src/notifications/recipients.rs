//! Who is told of a notification.

use sqlx::SqliteConnection;

use super::Notification;
use crate::accounts::notifications::{Channel, Person};
use crate::answers::Failure;
use crate::callers::Role;

pub struct Recipient {
    pub id: i64,
    pub email: Option<String>,
}

/// Everyone who may be told of this kind, and is on this channel: they chose it, or haven't chosen
/// and it is on by default. If it is about somebody's own print request, only they may be told.
/// Never someone whose account is disabled, or who did it themselves.
pub async fn told(
    database: &mut SqliteConnection,
    notification: &Notification,
    channel: Channel,
) -> Result<Vec<Recipient>, Failure> {
    let users = sqlx::query!(
        r#"SELECT id AS "id!", email, role AS "role: Role", requester AS "requester: bool",
                  "on" AS "chosen?: bool"
           FROM user LEFT JOIN notification_choice
               ON user_id = user.id AND kind = ?1 AND channel = ?2
           WHERE disabled_at IS NULL AND user.id IS NOT ?3 AND (?4 IS NULL OR user.id = ?4)
           ORDER BY user.id"#,
        notification.kind,
        channel,
        notification.actor,
        notification.requester
    )
    .fetch_all(database)
    .await?;
    let told = users.into_iter().filter_map(|user| {
        let person = Person {
            id: user.id,
            role: user.role,
            requester: user.requester,
            // Only matters for what is told to a request's own requester.
            has_requests: notification.requester == Some(user.id),
        };
        person
            .is_told(notification.kind, channel, user.chosen)
            .then_some(Recipient {
                id: user.id,
                email: user.email,
            })
    });
    Ok(told.collect())
}
