//! `POST /api/v1/requests`: a new request.

use std::collections::HashSet;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;

use super::choices;
use super::collections::place;
use super::detail::{Detail, answer};
use super::gates::Submits;
use super::history::{self, Entry, Kind, Who};
use super::model_details::ModelDetails;
use super::notices;
use super::request::PrintRequest;
use super::rules::{self, problems};
use super::status::Status;
use super::upload::Upload;
use crate::answers::Failure;
use crate::app::App;
use crate::catalog::CatalogSettings;
use crate::dates::{day_at, time_zone};
use crate::sent::Sent;
use crate::stock::Change;

pub async fn submit(
    State(app): State<App>,
    Sent {
        caller: Submits { caller, user },
        mut fields,
    }: Sent<Submits>,
) -> Result<(StatusCode, Json<Detail>), Failure> {
    let sent = rules::read(&mut fields)?;
    let sent = fields.finish(|| sent)?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let now = change.now;
    let today = day_at(now, &time_zone(&mut change, &app.settings).await?);
    let upload = Upload::find(&mut change, sent.upload, user).await?;
    let details = upload
        .as_ref()
        .and_then(|upload| upload.model_details.as_deref());
    let details = ModelDetails::read(details)?;
    let numbers = details.map_or_else(HashSet::new, |details| details.filament_numbers());

    let mut problems = problems(&sent, today, upload.is_some());
    let made = choices::make(&mut change, sent.choices, &[], &numbers).await?;
    let choices = made.unwrap_or_else(|problem| {
        problems.push(("choices", problem));
        Vec::new()
    });
    if !problems.is_empty() {
        return Err(Failure::InForm(problems));
    }

    let needed_by = sent.needed_by.map(|day| day.to_string());
    let at = now.stored();
    let request = sqlx::query_scalar!(
        r#"INSERT INTO print_request (requester_id, title, notes, quantity, needed_by, priority,
                                      link, status, job_count, created_at, updated_at)
           VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?9) RETURNING id AS "id!""#,
        user,
        sent.title,
        sent.notes,
        sent.quantity,
        needed_by,
        sent.priority,
        sent.link,
        Status::Submitted,
        at
    )
    .fetch_one(&mut *change)
    .await?;
    choices::replace(&mut change, request, &choices).await?;
    if let Some(upload) = &upload {
        upload.claim(&mut change, request).await?;
    }
    let who = Who::of(&caller);
    history::add(
        &mut change,
        request,
        Kind::Submitted,
        who,
        now,
        Entry::default(),
    )
    .await?;
    let request = PrintRequest::find(&mut change, &caller, request).await?;
    place(&mut change, &caller, &request, sent.collection.flatten()).await?;

    let database = change.finish().await?;
    let shown = answer(database, &app, settings, &caller, request.id).await?;
    notices::new_request(&app, &request).await;
    Ok((StatusCode::CREATED, shown))
}
