//! Photos of the finished print: storing them, and what is kept in the database about each. An
//! upload waits until a request is saved with it. The routes are in `photo_routes.rs`.

use std::collections::HashSet;
use std::fs;
use std::io;

use serde::Serialize;
use sqlx::SqliteConnection;
use time::Duration;
use tokio::task::spawn_blocking;
use uuid::{Builder, Uuid};

use super::files;
use super::history::{self, Entry, Kind, Who};
use super::names::clean_name;
use super::request::touch;
use crate::answers::Failure;
use crate::app::App;
use crate::decoder::to_hex;
use crate::pictures::Copies;
use crate::random;
use crate::stock::Change;
use crate::times::Time;

pub const MOST_PHOTOS: usize = 4;
/// How long an upload waits for a request to be saved with it.
const WAITS_FOR: Duration = Duration::days(1);

/// One that is saved with a request.
pub struct Photo {
    pub id: Uuid,
    /// The name on disk, and that of the smaller copy that emails show.
    pub stored_name: String,
    pub email_name: String,
    /// The name it was uploaded with.
    pub file_name: String,
}

impl Photo {
    /// The photo with this ID, if it is this request's.
    pub async fn find(
        database: &mut SqliteConnection,
        request: i64,
        id: Uuid,
    ) -> Result<Self, Failure> {
        let stored_id = id.simple().to_string();
        let found = sqlx::query!(
            "SELECT stored_name, email_stored_name, file_name FROM request_photo
             WHERE id = ? AND request_id = ?",
            stored_id,
            request
        )
        .fetch_optional(database)
        .await?;
        let found = found.ok_or_else(not_found)?;
        Ok(Self {
            id,
            stored_name: found.stored_name,
            email_name: found.email_stored_name,
            file_name: found.file_name,
        })
    }

    /// Its files are to be deleted once this is committed.
    pub async fn delete(&self, change: &mut Change) -> Result<(), Failure> {
        let stored_id = self.id.simple().to_string();
        sqlx::query!("DELETE FROM request_photo WHERE id = ?", stored_id)
            .execute(&mut **change)
            .await?;
        Ok(())
    }
}

pub fn not_found() -> Failure {
    Failure::NotFound("no such photo")
}

pub struct Upload {
    pub id: Uuid,
    pub name: String,
}

/// Keep a photo that this user uploaded, and delete the uploads that waited too long.
pub async fn store(app: &App, user: i64, name: &str, copies: Copies) -> Result<Upload, Failure> {
    let upload = Upload {
        id: Builder::from_random_bytes(random::bytes()?).into_uuid(),
        name: clean_name(name, &format!("photo{}", copies.ending)),
    };
    let random_name = |ending| random::bytes::<16>().map(|it| to_hex(&it).to_lowercase() + ending);
    let names = [random_name(copies.ending)?, random_name(".jpg")?];
    let kept = keep(app, user, &upload, &names, [copies.full, copies.small]).await;
    if kept.is_err() {
        names.iter().for_each(|name| files::delete(app, name));
    }
    kept.map(|()| upload)
}

async fn keep(
    app: &App,
    user: i64,
    upload: &Upload,
    names: &[String; 2],
    contents: [Vec<u8>; 2],
) -> Result<(), Failure> {
    let paths = [0, 1].map(|copy| files::path(app, &names[copy]));
    let written = spawn_blocking(move || -> io::Result<()> {
        for (path, content) in paths.iter().zip(contents) {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(path, content)?;
        }
        Ok(())
    });
    let written = written.await.map_err(io::Error::other).flatten();
    written.map_err(|error| Failure::broken("a photo's file", error))?;

    let mut change = Change::start(app).await?;
    let too_old = change.now.plus(-WAITS_FOR).stored();
    let old = sqlx::query!(
        "DELETE FROM request_photo WHERE request_id IS NULL AND uploaded_at < ?
         RETURNING stored_name, email_stored_name",
        too_old
    )
    .fetch_all(&mut *change)
    .await?;
    let id = upload.id.simple().to_string();
    let now = change.now.stored();
    sqlx::query!(
        "INSERT INTO request_photo (id, stored_name, email_stored_name, uploaded_by, uploaded_at,
                                    file_name)
         VALUES (?, ?, ?, ?, ?, ?)",
        id,
        names[0],
        names[1],
        user,
        now,
        upload.name
    )
    .execute(&mut *change)
    .await?;
    change.commit().await?;
    // Only now is it certain that no request is saved with them.
    for photo in old {
        files::delete(app, &photo.stored_name);
        files::delete(app, &photo.email_stored_name);
    }
    Ok(())
}

/// Save photos that this user uploaded with a request that is Done, or was picked up.
pub async fn add(
    change: &mut Change,
    request: i64,
    ids: &[Uuid],
    user: Option<i64>,
) -> Result<Vec<Photo>, Failure> {
    let mut known = HashSet::new();
    let mut photos = Vec::new();
    for id in ids.iter().filter(|id| known.insert(**id)) {
        let stored_id = id.simple().to_string();
        let found = sqlx::query!(
            "SELECT stored_name, email_stored_name, file_name FROM request_photo
             WHERE id = ? AND request_id IS NULL AND uploaded_by = ?",
            stored_id,
            user
        )
        .fetch_optional(&mut **change)
        .await?;
        let gone = refused("That photo's upload wasn't found. Upload it again.");
        let found = found.ok_or(gone)?;
        photos.push(Photo {
            id: *id,
            stored_name: found.stored_name,
            email_name: found.email_stored_name,
            file_name: found.file_name,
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
    for photo in &photos {
        let stored_id = photo.id.simple().to_string();
        sqlx::query!(
            "UPDATE request_photo SET request_id = ? WHERE id = ?",
            request,
            stored_id
        )
        .execute(&mut **change)
        .await?;
        let entry = Entry {
            note: Some(photo.file_name.clone()),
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
