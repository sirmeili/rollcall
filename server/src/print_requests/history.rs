//! What happened to a request, and who did it. Entries are only added.

use serde::Serialize;
use sqlx::SqliteConnection;

use super::model_details::from_json;
use crate::answers::Failure;
use crate::callers::Caller;
use crate::made_by::made_by;
use crate::times::Time;

#[derive(Clone, Copy, sqlx::Type)]
#[sqlx(rename_all = "snake_case")]
pub enum Kind {
    Submitted,
    Edited,
    PriorityChanged,
    StatusChanged,
    PhotoAdded,
    PhotoRemoved,
    HoldsChanged,
    /// Marked on the printer that `to` names.
    NextToPrint,
    /// Another request was marked on that printer instead.
    Unmarked,
    JobCountChanged,
    /// `to` is the ID of the print job.
    JobLinked,
    JobUnlinked,
    ResultCorrected,
    CollectionAdded,
    CollectionMoved,
    CollectionRemoved,
}

/// Who did it. Nobody: ADMIN_TOKEN, or the server by itself.
#[derive(Clone, Copy, Default)]
pub struct Who {
    pub user: Option<i64>,
    pub token: Option<i64>,
}

impl Who {
    pub fn of(caller: &Caller) -> Self {
        Self {
            user: caller.user_id(),
            token: caller.token_id(),
        }
    }
}

/// What an entry says besides its kind, who and when.
#[derive(Default)]
pub struct Entry {
    /// JSON: the names of the fields that an edit changed.
    pub fields: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub note: Option<String>,
    /// The server did it by itself.
    pub automatic: bool,
    /// The printer whose print job it is about, or made the server do it.
    pub printer: Option<String>,
    /// The names of collections as they were then.
    pub from_collection: Option<String>,
    pub to_collection: Option<String>,
}

pub async fn add(
    database: &mut SqliteConnection,
    request: i64,
    kind: Kind,
    who: Who,
    now: Time,
    entry: Entry,
) -> Result<(), Failure> {
    let now = now.stored();
    sqlx::query!(
        "INSERT INTO request_history (request_id, kind, user_id, machine_token_id, at, fields,
                                      from_value, to_value, note, from_collection, to_collection,
                                      automatic, printer_name)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        request,
        kind,
        who.user,
        who.token,
        now,
        entry.fields,
        entry.from,
        entry.to,
        entry.note,
        entry.from_collection,
        entry.to_collection,
        entry.automatic,
        entry.printer
    )
    .execute(database)
    .await?;
    Ok(())
}

/// An entry as the API shows it.
#[derive(Serialize)]
pub struct Shown {
    kind: String,
    username: Option<String>,
    /// The machine token that did it, also if it is revoked.
    token_name: Option<String>,
    at: Time,
    fields: Option<Vec<String>>,
    from_value: Option<String>,
    to_value: Option<String>,
    note: Option<String>,
    /// The server did it by itself.
    automatic: bool,
    /// The printer whose print job made the server do it.
    printer_name: Option<String>,
    from_collection: Option<String>,
    to_collection: Option<String>,
}

/// The newest first. Tokens don't get the names of collections (ADR-0031).
pub async fn read(
    database: &mut SqliteConnection,
    request: i64,
    caller: &Caller,
) -> Result<Vec<Shown>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT kind, username AS "username?", machine_token.name AS "token?",
                  at AS "at: Time", fields AS "fields: String", from_value, to_value, note,
                  automatic AS "automatic: bool", printer_name, from_collection, to_collection
           FROM request_history AS history
           LEFT JOIN user ON user.id = user_id
           LEFT JOIN machine_token ON machine_token.id = machine_token_id
           WHERE request_id = ? ORDER BY history.id DESC"#,
        request
    )
    .fetch_all(database)
    .await?;
    let sees_collections = caller.user_id().is_some();
    let shown = rows.into_iter().map(|row| {
        let by_token = row.username.is_none() && !row.automatic;
        Ok(Shown {
            kind: row.kind,
            token_name: by_token.then(|| made_by(None, row.token.as_deref())),
            username: row.username,
            at: row.at,
            fields: from_json(row.fields.as_deref())?,
            from_value: row.from_value,
            to_value: row.to_value,
            note: row.note,
            automatic: row.automatic,
            printer_name: row.printer_name,
            from_collection: row.from_collection.filter(|_| sees_collections),
            to_collection: row.to_collection.filter(|_| sees_collections),
        })
    });
    shown.collect()
}
