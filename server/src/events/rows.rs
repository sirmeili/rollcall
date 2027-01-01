//! An event as the API shows it, and reading it from the database.

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;
use uuid::Uuid;

use crate::answers::Failure;
use crate::made_by::made_by;
use crate::times::{Given, Time};

#[derive(Serialize)]
pub struct Event {
    id: String,
    spool_id: i64,
    product_name: String,
    color_rgba: String,
    /// received, opened, empty, or revert: the undoing of another event.
    #[serde(rename = "type")]
    kind: String,
    source: String,
    occurred_at: Given,
    recorded_at: Time,
    /// It didn't fit what was known about the spool.
    flagged: bool,
    device_id: Option<String>,
    device_name: Option<String>,
    username: Option<String>,
    /// The machine token's name, or "a token" for a change by hand that nobody is named for.
    token_name: Option<String>,
    /// The event that this one undid.
    reverts: Option<String>,
    /// The event that undid this one.
    reverted_by: Option<String>,
    can_undo: bool,
    /// The AMS opened a spool that it saw first, so it may have been a new one.
    pub can_accept_as_new: bool,
    reviewed_at: Option<Time>,
    reviewed_by: Option<String>,
}

impl Event {
    /// If it is this event, which a client recorded just now, show the time as the client gave
    /// it.
    pub fn show_as_given(&mut self, event: Uuid, at: Given) {
        if self.id == event.to_string() {
            self.occurred_at = at;
        }
    }
}

struct Row {
    id: String,
    spool_id: i64,
    product_name: String,
    color_rgba: String,
    kind: String,
    source: String,
    occurred_at: Time,
    recorded_at: Time,
    flagged: bool,
    device_id: Option<String>,
    device_name: Option<String>,
    username: Option<String>,
    token_name: Option<String>,
    reverts: Option<String>,
    reverted_by: Option<String>,
    is_the_spools_first: bool,
    reviewed_at: Option<Time>,
    reviewed_by_user: Option<String>,
    reviewed_by_token: Option<String>,
}

/// Read the events with these IDs, newest first.
pub async fn read(database: &mut SqliteConnection, ids: &[String]) -> Result<Vec<Event>, Failure> {
    let ids = json!(ids).to_string();
    let rows = sqlx::query_as!(
        Row,
        r#"
        SELECT
            event.id AS "id!",
            event.spool_id,
            product.display_name AS product_name,
            product.color_rgba,
            event.type AS kind,
            event.source,
            event.occurred_at AS "occurred_at: Time",
            event.recorded_at AS "recorded_at: Time",
            event.flagged AS "flagged: bool",
            event.device_id,
            device.name AS "device_name?",
            user.username AS "username?",
            machine_token.name AS "token_name?",
            event.payload_json ->> '$.reverts' AS "reverts?: String",
            event.reverted_by,
            -- Of those in effect, by when they happened.
            coalesce(event.id = (
                SELECT id FROM event AS other
                WHERE other.spool_id = event.spool_id AND other.reverted_by IS NULL
                  AND other.type IN ('received', 'opened', 'empty')
                ORDER BY other.occurred_at, other.recorded_at LIMIT 1
            ), 0) AS "is_the_spools_first!: bool",
            event.reviewed_at AS "reviewed_at: Time",
            reviewer.username AS "reviewed_by_user?",
            reviewer_token.name AS "reviewed_by_token?"
        FROM json_each(?) AS wanted
        JOIN event ON event.id = wanted.value
        JOIN spool ON spool.id = event.spool_id
        JOIN product ON product.id = spool.product_id
        LEFT JOIN device ON device.id = event.device_id
        LEFT JOIN user ON user.id = event.user_id
        LEFT JOIN machine_token ON machine_token.id = event.machine_token_id
        LEFT JOIN user AS reviewer ON reviewer.id = event.reviewed_by
        LEFT JOIN machine_token AS reviewer_token
            ON reviewer_token.id = event.reviewed_by_token_id
        ORDER BY event.recorded_at DESC, event.id
        "#,
        ids
    )
    .fetch_all(database)
    .await?;
    Ok(rows.into_iter().map(event).collect())
}

fn event(row: Row) -> Event {
    let in_effect = row.reverted_by.is_none();
    let is_undo = row.kind == "revert";
    let seen_first_by_ams = row.flagged
        && row.kind == "opened"
        && row.source == "ams"
        && in_effect
        && row.is_the_spools_first;
    let by_hand = matches!(row.source.as_str(), "ui" | "machine_token");
    let token_name = match row.token_name {
        None if by_hand && row.username.is_none() => Some(made_by(None, None)),
        name => name,
    };
    let reviewer = row.reviewed_at.map(|_| {
        made_by(
            row.reviewed_by_user.as_deref(),
            row.reviewed_by_token.as_deref(),
        )
    });
    Event {
        id: with_dashes(&row.id),
        spool_id: row.spool_id,
        product_name: row.product_name,
        color_rgba: row.color_rgba,
        kind: row.kind,
        source: row.source,
        occurred_at: row.occurred_at.into(),
        recorded_at: row.recorded_at,
        flagged: row.flagged,
        device_id: row.device_id,
        device_name: row.device_name,
        username: row.username,
        token_name,
        reverts: row.reverts.filter(|_| is_undo),
        reverted_by: row.reverted_by.as_deref().map(with_dashes),
        can_undo: !is_undo && in_effect,
        can_accept_as_new: seen_first_by_ams,
        reviewed_at: row.reviewed_at,
        reviewed_by: reviewer,
    }
}

/// An ID as the API writes it: the database's 32 digits, in groups of 8, 4, 4, 4 and 12.
fn with_dashes(id: &str) -> String {
    let mut written = String::with_capacity(36);
    for (place, digit) in id.chars().enumerate() {
        if matches!(place, 8 | 12 | 16 | 20) {
            written.push('-');
        }
        written.push(digit);
    }
    written
}
