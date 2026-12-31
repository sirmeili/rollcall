//! `GET /api/v1/spools/{id}`: a spool with its tags, its events, and the grams held on it.

use axum::Json;
use axum::extract::State;
use axum::http::Uri;
use serde::Serialize;
use sqlx::SqliteConnection;
use uuid::Uuid;

use super::rows::{Spool, read};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Role, Viewer};
use crate::events::{self, Event};
use crate::holds::{self, Hold};
use crate::print_requests::{self, HoldingRequest};
use crate::query::id_in_path;
use crate::tags::{Decoded, decoded};
use crate::times::{Given, Time};

#[derive(Serialize)]
pub struct Detail {
    #[serde(flatten)]
    held: Held,
    #[serde(flatten)]
    spool: Spool,
    notes: Option<String>,
    tags: Vec<Tag>,
    /// Newest first.
    events: Vec<Event>,
}

#[derive(Serialize)]
struct Held {
    held_g: i64,
    /// What isn't held. None if it isn't known.
    available_g: Option<i64>,
    /// More is held than is left. What a request that is printing holds doesn't count here: it
    /// is being used.
    over_held: bool,
    /// Only for Editors and Admins.
    holding_requests: Option<Vec<Request>>,
}

#[derive(Serialize)]
struct Request {
    id: i64,
    title: String,
}

#[derive(Serialize)]
struct Tag {
    uid: String,
    first_seen_at: Time,
    /// None if it couldn't be read.
    decoded: Option<Decoded>,
    decoder_version: Option<i64>,
}

pub async fn get_spool(
    viewer: Viewer,
    State(app): State<App>,
    uri: Uri,
) -> Result<Json<Detail>, Failure> {
    let id = id_in_path("spool_id", &uri)?;
    // One transaction, so every query sees the same spool.
    let mut database = app.database.connections().begin().await?;
    let detail = detail(&mut database, id, viewer.role).await?;
    database.commit().await?;
    Ok(Json(detail))
}

impl Detail {
    /// Show the time of an event that a client recorded just now as the client gave it.
    pub fn show_as_given(mut self, event: Uuid, at: Given) -> Self {
        for known in &mut self.events {
            known.show_as_given(event, at);
        }
        self
    }
}

/// All there is to know about one spool, for somebody with this role.
pub async fn detail(
    database: &mut SqliteConnection,
    id: i64,
    role: Role,
) -> Result<Detail, Failure> {
    let found = read(database, &[id]).await?.pop();
    let spool = found.ok_or(Failure::NotFound("no such spool"))?;
    let notes = sqlx::query_scalar!("SELECT notes FROM spool WHERE id = ?", id)
        .fetch_one(&mut *database)
        .await?;
    Ok(Detail {
        held: held(database, &spool, role).await?,
        spool,
        notes,
        tags: tags(database, id).await?,
        events: events::of_spool(database, id).await?,
    })
}

async fn held(database: &mut SqliteConnection, spool: &Spool, role: Role) -> Result<Held, Failure> {
    let holds = holds::on_spool(database, spool.id).await?;
    let requests = print_requests::holding(database, &holds).await?;
    let is_printing = |hold: &Hold| {
        requests
            .iter()
            .any(|r| r.printing && r.holds.contains(&hold.id))
    };

    let left = holds::grams_in_stock(&spool.state, spool.grams_left_g);
    let held_g = holds.iter().map(|hold| hold.grams).sum();
    let counted: i64 = holds
        .iter()
        .filter(|hold| !is_printing(hold))
        .map(|hold| hold.grams)
        .sum();
    Ok(Held {
        held_g,
        available_g: holds::available(left, held_g),
        over_held: left.is_some_and(|left| counted > left),
        holding_requests: (role >= Role::Editor).then(|| requests.into_iter().map(shown).collect()),
    })
}

fn shown(request: HoldingRequest) -> Request {
    Request {
        id: request.id,
        title: request.title,
    }
}

async fn tags(database: &mut SqliteConnection, spool: i64) -> Result<Vec<Tag>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT uid, first_seen_at AS "first_seen_at: Time",
                  decoded_json AS "decoded_json: String", decoder_version
           FROM tag WHERE spool_id = ? ORDER BY first_seen_at, id"#,
        spool
    )
    .fetch_all(database)
    .await?;
    let tags = rows.into_iter().map(|row| {
        Ok(Tag {
            uid: row.uid,
            first_seen_at: row.first_seen_at,
            decoded: decoded(row.decoded_json.as_deref())?,
            decoder_version: row.decoder_version,
        })
    });
    tags.collect()
}
