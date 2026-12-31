//! `POST /api/v1/requests/uploads`: a Requester sends a 3MF or an STL, before they submit or edit
//! the request that it is for. The body is the file itself, and its name is in the URL.
//!
//! It waits in `request_upload` until a request claims it (`upload.rs`). One that waits for a day
//! is deleted when the next file comes.

use std::path::Path;
use std::sync::Arc;

use axum::Json;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::StatusCode;
use http_body_util::{BodyExt, LengthLimitError, Limited};
use serde::Serialize;
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;
use uuid::Uuid;

use super::files;
use super::gates::Submits;
use super::model_details::ModelDetails;
use super::model_kind::ModelKind;
use super::model_reader::{read_details, unreadable};
use super::names::{LONGEST_NAME, clean_name};
use super::partial::Partial;
use crate::answers::Failure;
use crate::app::App;
use crate::around::LARGEST_MODEL_FILE;
use crate::body::UploadBody;
use crate::catalog::{CatalogSettings, Stock};
use crate::clock::Clock;
use crate::decoder::to_hex;
use crate::events::log::new_id;
use crate::query::Query;
use crate::random;
use crate::stock::Change;
use crate::times::Time;

const NOT_A_MODEL: &str = "That isn't a 3MF or STL file. Upload a .3mf or .stl model.";

/// How many files are read for their details at once. One can take a processor for seconds, and
/// some of the memory. The others wait for their turn.
static READERS: Semaphore = Semaphore::const_new(2);

#[derive(Serialize)]
pub struct Uploaded {
    /// What a request sends as its `upload_id`.
    id: Uuid,
    name: String,
    size: u64,
    kind: ModelKind,
    /// None for an STL.
    details: Option<ModelDetails>,
}

/// Who sent a file, and when.
struct Sent {
    user: i64,
    name: String,
    at: Time,
}

pub async fn upload(
    State(app): State<App>,
    request: Request,
) -> Result<(StatusCode, Json<Uploaded>), Failure> {
    let (mut head, body) = request.into_parts();
    // Also when it is refused before it was read: dropping this reads the rest.
    let body = Limited::new(UploadBody::new(body), LARGEST_MODEL_FILE);
    let Submits { user, .. } = Submits::from_request_parts(&mut head, &app).await?;
    let mut query = Query::parse(head.uri.query().unwrap_or_default());
    let name = query.text("name", LONGEST_NAME).unwrap_or_default();
    query.check()?;

    let sent = Sent {
        user,
        name,
        at: app.now(),
    };
    delete_unclaimed(&app).await?;
    let stored_name = to_hex(&random::bytes::<16>()?).to_lowercase();
    let partial = receive(&app, &stored_name, body).await?;

    // From here on it is finished also if the client goes away. A task that is dropped halfway
    // could leave a file that the database doesn't know, or the reverse.
    let settings = CatalogSettings::read(&app).await?;
    let finishing = tokio::spawn(finish(app.clone(), sent, stored_name, partial));
    let mut uploaded = finishing.await.map_err(|error| failed(&error))??;
    if let Some(details) = &mut uploaded.details {
        let mut database = app.database.connections().acquire().await?;
        details.suggest(&Stock::read(&mut database).await?, settings.cutoff);
    }
    Ok((StatusCode::CREATED, Json(uploaded)))
}

fn failed(error: &dyn std::fmt::Display) -> Failure {
    Failure::broken("a model file", error)
}

/// Delete the uploads that no request claimed for a day.
///
/// The rows go first, while no request can be saved, and their files after that is committed. So a
/// request that claims an upload at this moment either has it, with its file, or is told that it
/// is gone.
async fn delete_unclaimed(app: &App) -> Result<(), Failure> {
    let mut change = Change::start(app).await?;
    let a_day_ago = change.now.plus_days(-1).stored();
    let deleted = sqlx::query_scalar!(
        "DELETE FROM request_upload WHERE created_at < ? RETURNING stored_name",
        a_day_ago
    )
    .fetch_all(&mut *change)
    .await?;
    change.commit().await?;
    for stored_name in deleted {
        files::delete(app, &stored_name);
    }
    Ok(())
}

/// Write the body to a file as it arrives.
async fn receive(
    app: &App,
    stored_name: &str,
    mut body: Limited<UploadBody>,
) -> Result<Partial, Failure> {
    let (folder, name) = (files::folder(app), stored_name.to_owned());
    let mut partial = off_the_runtime(move || Partial::create(&folder, &name)).await?;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|error| not_whole(&*error))?;
        if let Ok(piece) = frame.into_data() {
            // If the client goes away now, this drops the file when the piece is written.
            partial = off_the_runtime(move || partial.write(&piece).map(|()| partial)).await?;
        }
    }
    Ok(partial)
}

fn not_whole(error: &(dyn std::error::Error + Send + Sync + 'static)) -> Failure {
    if error.is::<LengthLimitError>() {
        Failure::TooLarge
    } else {
        // The client went away, so nobody reads this.
        Failure::Refused(StatusCode::BAD_REQUEST, "upload not finished")
    }
}

/// Run something that waits for the disk or takes long, without keeping other requests waiting.
async fn off_the_runtime<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, Failure> {
    let done = spawn_blocking(work).await.map_err(|error| failed(&error))?;
    done.map_err(|error| failed(&error))
}

/// Look at what was sent, and keep it if it is a model.
async fn finish(
    app: App,
    sent: Sent,
    stored_name: String,
    mut partial: Partial,
) -> Result<Uploaded, Failure> {
    let look = move || Ok((ModelKind::of(&mut partial.file, partial.size)?, partial));
    let (kind, mut partial) = off_the_runtime(look).await?;
    let kind = kind.ok_or_else(|| Failure::InForm(vec![("file", NOT_A_MODEL)]))?;
    let new_name = stored_name.clone();
    let partial = off_the_runtime(move || partial.rename(&new_name).map(|()| partial)).await?;
    let details = match kind {
        ModelKind::ThreeMf => Some(details_of(&app, &stored_name).await),
        ModelKind::Stl => None,
    };

    let uploaded = Uploaded {
        id: new_id()?,
        name: clean_name(&sent.name, &format!("model.{}", kind.name())),
        size: partial.size,
        kind,
        details,
    };
    let mut change = Change::start(&app).await?;
    uploaded
        .add(&mut change, &sent, &stored_name, &partial.hash())
        .await?;
    change.commit().await?;
    partial.keep();
    Ok(uploaded)
}

/// A file whose details can't be read is kept all the same, whatever went wrong.
async fn details_of(app: &App, stored_name: &str) -> ModelDetails {
    let (path, clock) = (files::path(app, stored_name), app.clock());
    let _turn = READERS.acquire().await;
    read_details_at(&path, clock).await
}

/// Read the details of a stored 3MF, away from the runtime.
pub async fn read_details_at(path: &Path, clock: Arc<dyn Clock>) -> ModelDetails {
    let path = path.to_owned();
    let read = move || std::fs::File::open(path).map(|file| read_details(file, &*clock));
    off_the_runtime(read).await.unwrap_or_else(|failure| {
        eprintln!("rollcall: a model file's details couldn't be read: {failure:?}");
        unreadable()
    })
}

impl Uploaded {
    async fn add(
        &self,
        change: &mut Change,
        sent: &Sent,
        stored_name: &str,
        hash: &str,
    ) -> Result<(), Failure> {
        let id = self.id.simple().to_string();
        let size = i64::try_from(self.size).map_err(|error| failed(&error))?;
        let kind = self.kind.name();
        let details = match &self.details {
            Some(details) => details.to_stored()?,
            // As the Python server writes it.
            None => "null".to_owned(),
        };
        let at = sent.at.stored();
        sqlx::query!(
            "INSERT INTO request_upload
                 (id, user_id, stored_name, file_name, size, sha256, kind, model_details,
                  created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            sent.user,
            stored_name,
            self.name,
            size,
            hash,
            kind,
            details,
            at
        )
        .execute(&mut **change)
        .await?;
        Ok(())
    }
}
