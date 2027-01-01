//! A notification on phones.

use serde_json::json;
use sqlx::SqliteConnection;

use super::Notification;
use super::recipients::Recipient;
use crate::answers::Failure;
use crate::push::PhoneNotification;

/// The device IDs of these people's phones that are registered for notifications, person by person.
pub async fn phones_of(
    database: &mut SqliteConnection,
    people: &[Recipient],
) -> Result<Vec<String>, Failure> {
    let people: Vec<i64> = people.iter().map(|person| person.id).collect();
    let people = json!(people).to_string();
    let phones = sqlx::query_scalar!(
        r#"SELECT device_id AS "phone!"
           FROM push_endpoint JOIN device ON device.id = device_id
           WHERE revoked_at IS NULL AND user_id IN (SELECT value FROM json_each(?))
           ORDER BY user_id, device_id"#,
        people
    )
    .fetch_all(database)
    .await?;
    Ok(phones)
}

pub fn payload(notification: &Notification) -> String {
    let notification = PhoneNotification {
        kind: notification.kind.name().to_owned(),
        title: notification.subject.clone(),
        text: notification.sentence.clone(),
        path: notification.path.clone(),
        photo: notification.phone_photo.clone(),
    };
    notification.payload()
}
