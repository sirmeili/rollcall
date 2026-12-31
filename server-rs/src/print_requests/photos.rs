//! Photos of the finished print. They are uploaded first, by the Python server's route, and wait
//! there until a request is saved with them.

use std::collections::HashSet;

use serde::Serialize;
use sqlx::SqliteConnection;
use uuid::Uuid;

use super::history::{self, Entry, Kind, Who};
use super::request::touch;
use crate::answers::Failure;
use crate::stock::Change;
use crate::times::Time;

pub const MOST_PHOTOS: usize = 4;

/// One that was saved with a request.
pub struct Photo {
    pub id: Uuid,
    /// The name on disk of the smaller copy that emails show.
    pub email_name: String,
}

/// Save photos that this user uploaded with a request that is Done.
pub async fn add(
    change: &mut Change,
    request: i64,
    ids: &[Uuid],
    user: Option<i64>,
) -> Result<Vec<Photo>, Failure> {
    let mut known = HashSet::new();
    let mut photos = Vec::new();
    let mut names = Vec::new();
    for id in ids.iter().filter(|id| known.insert(**id)) {
        let stored_id = id.simple().to_string();
        let found = sqlx::query!(
            "SELECT email_stored_name, file_name FROM request_photo
             WHERE id = ? AND request_id IS NULL AND uploaded_by = ?",
            stored_id,
            user
        )
        .fetch_optional(&mut **change)
        .await?;
        let gone = refused("That photo's upload wasn't found. Upload it again.");
        let found = found.ok_or(gone)?;
        names.push(found.file_name);
        photos.push(Photo {
            id: *id,
            email_name: found.email_stored_name,
        });
    }
    let before = sqlx::query_scalar!(
        "SELECT count(*) FROM request_photo WHERE request_id = ?",
        request
    )
    .fetch_one(&mut **change)
    .await?;
    if usize::try_from(before).unwrap_or(usize::MAX) + photos.len() > MOST_PHOTOS {
        return Err(refused("A request can have up to 4 photos."));
    }
    let now = change.now;
    for (photo, name) in photos.iter().zip(names) {
        let stored_id = photo.id.simple().to_string();
        sqlx::query!(
            "UPDATE request_photo SET request_id = ? WHERE id = ?",
            request,
            stored_id
        )
        .execute(&mut **change)
        .await?;
        let entry = Entry {
            note: Some(name),
            ..Entry::default()
        };
        let who = Who { user, token: None };
        history::add(change, request, Kind::PhotoAdded, who, now, entry).await?;
    }
    if !photos.is_empty() {
        touch(change, request, now).await?;
    }
    Ok(photos)
}

pub fn refused(why: &'static str) -> Failure {
    Failure::InForm(vec![("photos", why)])
}

#[derive(Serialize)]
pub struct Shown {
    /// With hyphens, as in the photo's address.
    id: String,
    name: String,
    uploaded_at: Time,
}

/// A request's photos, the oldest first.
pub async fn read(database: &mut SqliteConnection, request: i64) -> Result<Vec<Shown>, Failure> {
    let rows = sqlx::query!(
        r#"SELECT id, file_name AS name, uploaded_at AS "uploaded_at: Time"
           FROM request_photo WHERE request_id = ? ORDER BY uploaded_at, id"#,
        request
    )
    .fetch_all(database)
    .await?;
    let shown = rows.into_iter().map(|row| {
        let id = Uuid::parse_str(&row.id);
        let id = id.map_err(|error| Failure::broken("a photo's ID", error))?;
        Ok(Shown {
            id: id.to_string(),
            name: row.name,
            uploaded_at: row.uploaded_at,
        })
    });
    shown.collect()
}
