//! Uploading a photo, saving uploads with a request that is Done, removing one, and showing one.
//!
//! An upload waits for a request to be saved with it, here or in the move to Done. One that waits
//! for a day is deleted when the next is uploaded.

use std::io::{self, ErrorKind};

use axum::Json;
use axum::body::Body;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::header::CONTENT_DISPOSITION;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri};
use axum::response::Response;
use serde::Serialize;
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;

use super::detail::{Answer, answer};
use super::gates::{ChangesPhotos, Opens};
use super::history::{self, Entry, Kind, Who};
use super::names::{LONGEST_NAME, content_disposition};
use super::photos::{self, MOST_PHOTOS, Photo, Upload};
use super::request::{PrintRequest, touch};
use super::status::Status;
use super::{files, notices};
use crate::answers::Failure;
use crate::app::App;
use crate::around::LARGEST_PHOTO;
use crate::body::UploadBody;
use crate::catalog::CatalogSettings;
use crate::pictures::{self, Mistake};
use crate::query::{Query, number_before_last, number_before_two, uuid_in_path};
use crate::sent::{Sent, read_body};
use crate::stock::Change;
use crate::values::uuid;
use crate::web_app::File;

/// One of 40 megapixels takes some 250 MB of memory while its copies are made.
static BEING_READ: Semaphore = Semaphore::const_new(2);

#[derive(Serialize)]
pub struct Uploaded {
    /// Send it in `photo_ids` to save the photo with a request.
    id: String,
    name: String,
}

/// `POST /api/v1/requests/photo-uploads`: the body is the photo itself.
pub async fn upload_photo(
    State(app): State<App>,
    request: Request,
) -> Result<(StatusCode, Json<Uploaded>), Failure> {
    let (mut head, body) = request.into_parts();
    // Also when it is refused before it was read: dropping this reads the rest.
    let body = Body::new(UploadBody::new(body));
    let ChangesPhotos { user, .. } = ChangesPhotos::from_request_parts(&mut head, &app).await?;
    let mut query = Query::parse(head.uri.query().unwrap_or_default());
    let name = query.text("name", LONGEST_NAME).unwrap_or_default();
    query.check()?;
    let file = read_body(body, LARGEST_PHOTO).await?;
    let turn = BEING_READ.acquire().await;
    let turn = turn.map_err(|error| Failure::broken("a photo", error))?;
    // A task of its own, so that it is also finished when the client goes away: its files would
    // stay without a row in the database.
    let stored = tokio::spawn(async move {
        let copies = spawn_blocking(move || {
            let _turn = turn;
            pictures::copies(&file)
        });
        let copies = copies
            .await
            // Whatever breaks it isn't a photo.
            .unwrap_or(Err(Mistake::NotAPicture))
            .map_err(|mistake| {
                let why = match mistake {
                    Mistake::NotAPicture => "That isn't a JPEG or PNG photo.",
                    Mistake::TooManyPixels => {
                        "That photo is too large. Use one under 40 megapixels."
                    }
                };
                Failure::InForm(vec![("photo", why)])
            })?;
        photos::store(&app, user, &name, copies).await
    });
    let stored = stored.await;
    let Upload { id, name } = stored.map_err(|error| Failure::broken("a photo", error))??;
    let id = id.to_string();
    Ok((StatusCode::CREATED, Json(Uploaded { id, name })))
}

/// `POST /api/v1/requests/{id}/photos`
pub async fn add_photos(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: ChangesPhotos { caller, user },
        mut fields,
    }: Sent<ChangesPhotos>,
) -> Answer {
    let id = fields.of_path(number_before_last("request_id", &uri));
    let uploads = fields.values("photo_ids", 1, MOST_PHOTOS, uuid);
    let (id, uploads) = fields.finish(|| Some((id?, uploads?)))?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    check_status(&request)?;
    let added = photos::add(&mut change, id, &uploads, Some(user)).await?;
    let database = change.finish().await?;
    let shown = answer(database, &app, settings, &caller, id).await?;
    notices::new_photos(&app, &request, user, &added).await;
    Ok(shown)
}

/// `DELETE /api/v1/requests/{id}/photos/{photo}`
pub async fn remove_photo(
    ChangesPhotos { caller, .. }: ChangesPhotos,
    State(app): State<App>,
    uri: Uri,
) -> Answer {
    let mut query = Query::parse("");
    let id = query.of_path(number_before_two("request_id", &uri));
    let photo = query.of_path(uuid_in_path("photo_id", &uri));
    let (id, photo) = query.finish(|| Some((id?, photo?)))?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    let photo = Photo::find(&mut change, id, photo).await?;
    check_status(&request)?;
    photo.delete(&mut change).await?;
    let now = change.now;
    let entry = Entry {
        note: Some(photo.file_name),
        ..Entry::default()
    };
    let who = Who::of(&caller);
    history::add(&mut change, id, Kind::PhotoRemoved, who, now, entry).await?;
    touch(&mut change, id, now).await?;
    let database = change.finish().await?;
    let shown = answer(database, &app, settings, &caller, id).await?;
    files::delete(&app, &photo.stored_name);
    files::delete(&app, &photo.email_name);
    Ok(shown)
}

fn check_status(request: &PrintRequest) -> Result<(), Failure> {
    if matches!(request.status, Status::Done | Status::PickedUp) {
        return Ok(());
    }
    Err(photos::refused(
        "Photos can be added or removed only while the request is Done or Picked Up.",
    ))
}

/// `GET /api/v1/requests/{id}/photos/{photo}`: for everyone who sees the request. It is always sent
/// as a picture, so that a browser takes it for nothing else.
pub async fn get_photo(
    Opens(caller): Opens,
    State(app): State<App>,
    uri: Uri,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let mut query = Query::parse("");
    let id = query.of_path(number_before_two("request_id", &uri));
    let photo = query.of_path(uuid_in_path("photo_id", &uri));
    let (id, photo) = query.finish(|| Some((id?, photo?)))?;

    let mut database = app.database.connections().acquire().await?;
    PrintRequest::find(&mut database, &caller, id).await?;
    let photo = Photo::find(&mut database, id, photo).await?;
    drop(database);
    let path = files::path(&app, &photo.stored_name);
    let file = spawn_blocking(move || File::read(&path)).await;
    let file = file.unwrap_or_else(|error| Err(io::Error::other(error)));
    let file = file.map_err(|error| match error.kind() {
        // A restored backup has no files.
        ErrorKind::NotFound => photos::not_found(),
        _ => Failure::broken("a photo", error),
    })?;
    let mut shown = file.answer(&headers);
    if shown.status().is_success() {
        let name = HeaderValue::from_str(&content_disposition(&photo.file_name, "inline"));
        let name = name.map_err(|error| Failure::broken("a photo's name", error))?;
        shown.headers_mut().insert(CONTENT_DISPOSITION, name);
    }
    Ok(shown)
}
