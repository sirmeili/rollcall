//! What is changed about a request that isn't its status: all of it, by its requester
//! (`PATCH /api/v1/requests/{id}`), and its priority, by an Editor.

use std::collections::HashSet;

use axum::extract::State;
use axum::http::Uri;
use serde_json::json;

use super::collections::place;
use super::detail::{Answer, answer};
use super::gates::{Edits, NOT_A_REQUESTER, forbidden};
use super::history::{self, Entry, Kind, Who};
use super::model_details::ModelDetails;
use super::request::{PrintRequest, touch};
use super::rules::{self, problems};
use super::status::Status;
use super::upload::Upload;
use super::{choices, files};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::{Caller, Editor};
use crate::catalog::CatalogSettings;
use crate::dates::{day_at, time_zone};
use crate::fields::{choice, flag};
use crate::python;
use crate::query::number_before_last;
use crate::sent::Sent;
use crate::stock::Change;

/// Why the caller can't edit a request. None: they can.
pub fn why_not_editable(caller: &Caller, request: &PrintRequest) -> Option<&'static str> {
    match caller {
        Caller::User(user) if user.id == request.requester_id => {
            if !user.requester {
                Some(NOT_A_REQUESTER)
            } else if request.status != Status::Submitted {
                Some("Only a Submitted request can be edited.")
            } else {
                None
            }
        }
        _ => Some("Only the requester can edit a request."),
    }
}

pub async fn edit(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Edits { caller, user },
        mut fields,
    }: Sent<Edits>,
) -> Answer {
    let id = fields.number_in_path("request_id", &uri);
    let sent = rules::read(&mut fields)?;
    let remove_file = fields.or_default("remove_file", false, flag);
    let (id, sent, remove_file) = fields.finish(|| Some((id?, sent?, remove_file?)))?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let now = change.now;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    if let Some(why) = why_not_editable(&caller, &request) {
        return Err(forbidden(why));
    }
    let today = day_at(now, &time_zone(&mut change, &app.settings).await?);
    let upload = Upload::find(&mut change, sent.upload, user).await?;

    let old_file = request.file_stored_name.as_deref();
    let kept_file = old_file.filter(|_| !remove_file && upload.is_none());
    let has_file = upload.is_some() || kept_file.is_some_and(|name| files::is_there(&app, name));
    let details = match &upload {
        Some(upload) => upload.model_details.as_deref(),
        None => request.model_details.as_deref().filter(|_| !remove_file),
    };
    let numbers = ModelDetails::read(details)?;
    let numbers = numbers.map_or_else(HashSet::new, |details| details.filament_numbers());

    let mut problems = problems(&sent, today, has_file);
    let old_choices = choices::read(&mut change, id).await?;
    let made = choices::make(&mut change, sent.choices, &old_choices, &numbers).await?;
    let new_choices = made.unwrap_or_else(|problem| {
        problems.push(("choices", problem));
        Vec::new()
    });
    if !problems.is_empty() {
        return Err(Failure::InForm(problems));
    }

    let needed_by = sent.needed_by.map(|day| day.to_string());
    let has_new_file = upload.is_some() || (remove_file && old_file.is_some());
    let same_choices = old_choices.len() == new_choices.len()
        && old_choices
            .iter()
            .zip(&new_choices)
            .all(|(old, new)| old.is_like(new));
    let changed: Vec<&str> = [
        ("title", request.title != sent.title),
        ("quantity", request.quantity != sent.quantity),
        ("needed_by", request.needed_by != needed_by),
        ("priority", request.priority != sent.priority),
        ("link", request.link != sent.link),
        ("notes", request.notes != sent.notes),
        ("file", has_new_file),
        ("filament", !same_choices),
    ]
    .into_iter()
    .filter_map(|(name, is_changed)| is_changed.then_some(name))
    .collect();

    if !changed.is_empty() {
        let at = now.stored();
        sqlx::query!(
            "UPDATE print_request SET title = ?, notes = ?, quantity = ?, needed_by = ?,
                                      priority = ?, link = ?, updated_at = ? WHERE id = ?",
            sent.title,
            sent.notes,
            sent.quantity,
            needed_by,
            sent.priority,
            sent.link,
            at,
            id
        )
        .execute(&mut *change)
        .await?;
        if let Some(upload) = &upload {
            upload.claim(&mut change, id).await?;
        } else if has_new_file {
            drop_file(&mut change, id).await?;
        }
        if !same_choices {
            choices::replace(&mut change, id, &new_choices).await?;
        }
        let entry = Entry {
            fields: Some(python::json(&json!(changed))),
            ..Entry::default()
        };
        history::add(&mut change, id, Kind::Edited, Who::of(&caller), now, entry).await?;
    }
    if let Some(collection) = sent.collection {
        place(&mut change, &caller, &request, collection).await?;
    }

    let database = change.finish().await?;
    let shown = answer(database, &app, settings, &caller, id).await?;
    if let Some(old_file) = old_file.filter(|_| has_new_file) {
        files::delete(&app, old_file);
    }
    Ok(shown)
}

async fn drop_file(change: &mut Change, request: i64) -> Result<(), Failure> {
    // `null` is what the Python server writes for no details.
    sqlx::query!(
        "UPDATE print_request SET file_stored_name = NULL, file_name = NULL, file_size = NULL,
             file_sha256 = NULL, file_kind = NULL, model_details = 'null' WHERE id = ?",
        request
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}

/// `POST /api/v1/requests/{id}/priority`
pub async fn change_priority(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Editor(caller),
        mut fields,
    }: Sent<Editor>,
) -> Answer {
    let id = fields.of_path(number_before_last("request_id", &uri));
    let priority = fields.required("priority", choice);
    let (id, priority) = fields.finish(|| Some((id?, priority?)))?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    if request.status.is_closed() {
        return Err(forbidden("A closed request's priority can't be changed."));
    }
    if request.priority != priority {
        sqlx::query!(
            "UPDATE print_request SET priority = ? WHERE id = ?",
            priority,
            id
        )
        .execute(&mut *change)
        .await?;
        let now = change.now;
        touch(&mut change, id, now).await?;
        let entry = Entry {
            from: Some(request.priority.name().to_owned()),
            to: Some(priority.name().to_owned()),
            ..Entry::default()
        };
        let (kind, who) = (Kind::PriorityChanged, Who::of(&caller));
        history::add(&mut change, id, kind, who, now, entry).await?;
    }
    answer(change.finish().await?, &app, settings, &caller, id).await
}
