//! The routes of `/api/v1/collections`, and putting a request in one.
//!
//! - A name is 1 to 100 characters without the spaces around it, and one owner has it once,
//!   whatever its case. A description is up to 2,000 characters. Both are counted as sent.
//! - A new owner is an account that isn't disabled.
//! - Only a print job that has ended and belongs to no request is put in one. It is then the
//!   owner's use, so the person it had is cleared.

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use sqlx::SqliteConnection;

use super::filter::Filter;
use super::filter::{FilteredTotals, LONGEST, filtered_totals, matching};
use super::labels::{self, distinct};
use super::shown::{Collection, Detail, Row, detail_of, rows_of};
use super::{NO_SUCH_COLLECTION, place};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Caller;
use crate::catalog::CatalogSettings;
use crate::fields::text;
use crate::json::Json as Value;
use crate::print_requests::access::{may_see_collection, runs_printing};
use crate::print_requests::detail::{Answer, answer};
use crate::print_requests::fixing::{Job, NO_SUCH_JOB};
use crate::print_requests::gates::{Collects, forbidden};
use crate::print_requests::history::{self, Entry, Kind, Who};
use crate::print_requests::request::PrintRequest;
use crate::query::{Query, id_in_path, number_before_last, number_before_two, number_in_path};
use crate::sent::Sent;
use crate::spaces::without_spaces;
use crate::stock::Change;
use crate::values::number;

type Shown = Result<Json<Detail>, Failure>;

/// `GET /api/v1/collections`: those the caller sees that match the filters, the one with the
/// latest news first.
pub async fn list_collections(
    Collects { caller, user }: Collects,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Vec<Row>>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let filter = Filter::read(&mut query);
    query.check()?;
    let mut database = app.database.connections().begin().await?;
    let found = matching(&mut database, user, runs_printing(&caller), &filter).await?;
    let rows = rows_of(&mut database, found).await?;
    database.commit().await?;
    Ok(Json(rows))
}

/// `GET /api/v1/collections/totals`: what those that match used, as the list has them.
pub async fn collection_totals(
    Collects { caller, user }: Collects,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<FilteredTotals>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let filter = Filter::read(&mut query);
    query.check()?;
    let every = runs_printing(&caller);
    let mut database = app.database.connections().begin().await?;
    let found = matching(&mut database, user, every, &filter).await?;
    let totals = filtered_totals(&mut database, &found, every, &filter).await?;
    database.commit().await?;
    Ok(Json(totals))
}

/// `GET /api/v1/collections/labels`: for typing ahead.
pub async fn collection_labels(
    Collects { caller, user }: Collects,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Vec<String>>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let prefix = query.text("prefix", LONGEST).unwrap_or_default();
    query.check()?;
    let owner = seen_by(&caller, user);
    let mut database = app.database.connections().acquire().await?;
    Ok(Json(labels::offered(&mut database, owner, &prefix).await?))
}

/// `POST /api/v1/collections`: a new one, the caller's.
pub async fn create_collection(
    State(app): State<App>,
    Sent {
        caller: Collects { caller, user },
        mut fields,
    }: Sent<Collects>,
) -> Result<Response, Failure> {
    let name = fields.required("name", text(0, 100));
    let description = fields.or_default("description", String::new(), text(0, 2000));
    let (name, description) = fields.finish(|| Some((name?, description?)))?;

    let mut change = Change::start(&app).await?;
    let name = check_name(&name)?;
    if taken_by(&mut change, Some(user), &name, None)
        .await?
        .is_some()
    {
        let problem = format!("You already have a collection called {name}.");
        return Err(Failure::InField("name", problem));
    }
    let description = without_spaces(&description);
    let now = change.now.stored();
    let id = sqlx::query!(
        "INSERT INTO collection (name, description, owner_id, created_at) VALUES (?, ?, ?, ?)",
        name,
        description,
        user,
        now
    )
    .execute(&mut *change)
    .await?
    .last_insert_rowid();
    let shown = saved(change, &caller, id).await?;
    Ok((StatusCode::CREATED, shown).into_response())
}

/// `GET /api/v1/collections/{id}`.
pub async fn get_collection(
    Collects { caller, .. }: Collects,
    State(app): State<App>,
    uri: Uri,
) -> Shown {
    let id = id_in_path("collection_id", &uri)?;
    let mut database = app.database.connections().begin().await?;
    let found = find(&mut database, &caller, id).await?;
    let detail = detail_of(&mut database, &caller, found).await?;
    database.commit().await?;
    Ok(Json(detail))
}

/// `PATCH /api/v1/collections/{id}`: rename it and describe it anew.
pub async fn edit_collection(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Collects { caller, user },
        mut fields,
    }: Sent<Collects>,
) -> Shown {
    let id = fields.number_in_path("collection_id", &uri);
    let name = fields.required("name", text(0, 100));
    let description = fields.or_default("description", String::new(), text(0, 2000));
    let (id, name, description) = fields.finish(|| Some((id?, name?, description?)))?;

    let mut change = Change::start(&app).await?;
    let found = find(&mut change, &caller, id).await?;
    let name = check_name(&name)?;
    if let Some(owner) = taken_by(&mut change, found.owner_id, &name, Some(id)).await? {
        let whose = whose(owner, user);
        return Err(Failure::InField(
            "name",
            format!("{whose} a collection called {name}."),
        ));
    }
    if name != found.name {
        let now = change.now.stored();
        sqlx::query!(
            "UPDATE collection SET name = ?, renamed_at = ? WHERE id = ?",
            name,
            now,
            id
        )
        .execute(&mut *change)
        .await?;
    }
    let description = without_spaces(&description);
    sqlx::query!(
        "UPDATE collection SET description = ? WHERE id = ?",
        description,
        id
    )
    .execute(&mut *change)
    .await?;
    saved(change, &caller, id).await
}

/// `PUT /api/v1/collections/{id}/owner`: hand it to another account.
pub async fn change_owner(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Collects { caller, user },
        mut fields,
    }: Sent<Collects>,
) -> Shown {
    let id = fields.of_path(number_before_last("collection_id", &uri));
    let owner = fields.required("owner_id", number);
    let (id, owner) = fields.finish(|| Some((id?, owner?)))?;

    let mut change = Change::start(&app).await?;
    let found = find(&mut change, &caller, id).await?;
    if !runs_printing(&caller) {
        let why = "Only an Editor or Admin hands a collection to another owner.";
        return Err(forbidden(why));
    }
    let new = sqlx::query!(
        r#"SELECT id AS "id!", username FROM user WHERE id = ? AND disabled_at IS NULL"#,
        owner
    )
    .fetch_optional(&mut *change)
    .await?;
    let why = "Choose an account that isn't disabled.";
    let new = new.ok_or(Failure::InForm(vec![("owner_id", why)]))?;
    if taken_by(&mut change, Some(new.id), &found.name, Some(id))
        .await?
        .is_some()
    {
        let whose = whose((new.id, new.username), user);
        let problem = format!("{whose} a collection called {}.", found.name);
        return Err(Failure::InField("owner_id", problem));
    }
    sqlx::query!(
        "UPDATE collection SET owner_id = ? WHERE id = ?",
        new.id,
        id
    )
    .execute(&mut *change)
    .await?;
    saved(change, &caller, id).await
}

/// `PUT /api/v1/collections/{id}/labels`: these are its labels now.
pub async fn label_collection(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Collects { caller, user },
        mut fields,
    }: Sent<Collects>,
) -> Shown {
    let id = fields.of_path(number_before_last("collection_id", &uri));
    let labels = fields.values("labels", 0, 100, |label| text(0, 200)(label));
    let (id, labels) = fields.finish(|| Some((id?, labels?)))?;

    let mut change = Change::start(&app).await?;
    find(&mut change, &caller, id).await?;
    let labels = distinct(labels)?;
    labels::put(&mut change, id, &labels, seen_by(&caller, user)).await?;
    saved(change, &caller, id).await
}

/// `DELETE /api/v1/collections/{id}`. What is in it stays, and its requests' history says what
/// they were in.
pub async fn delete_collection(
    Collects { caller, .. }: Collects,
    State(app): State<App>,
    uri: Uri,
) -> Result<StatusCode, Failure> {
    let id = id_in_path("collection_id", &uri)?;
    let mut change = Change::start(&app).await?;
    let found = find(&mut change, &caller, id).await?;
    let inside = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM print_request WHERE collection_id = ? ORDER BY id"#,
        id
    )
    .fetch_all(&mut *change)
    .await?;
    let now = change.now;
    for request in inside {
        let entry = Entry {
            from_collection: Some(found.name.clone()),
            ..Entry::default()
        };
        let who = Who::of(&caller);
        history::add(
            &mut change,
            request,
            Kind::CollectionRemoved,
            who,
            now,
            entry,
        )
        .await?;
    }
    sqlx::query!(
        "UPDATE print_request SET collection_id = NULL, collection_put_in_at = NULL
         WHERE collection_id = ?",
        id
    )
    .execute(&mut *change)
    .await?;
    sqlx::query!("DELETE FROM collection_label WHERE collection_id = ?", id)
        .execute(&mut *change)
        .await?;
    sqlx::query!(
        "DELETE FROM collection_print_job WHERE collection_id = ?",
        id
    )
    .execute(&mut *change)
    .await?;
    sqlx::query!("DELETE FROM collection WHERE id = ?", id)
        .execute(&mut *change)
        .await?;
    change.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/v1/collections/{id}/print-jobs/{job}`: put in a print job of nobody's request, such
/// as a test print, or move it here from another.
pub async fn put_job_in(
    Collects { caller, user }: Collects,
    State(app): State<App>,
    uri: Uri,
) -> Shown {
    let (id, job) = job_in_path(&caller, &uri)?;
    let mut change = Change::start(&app).await?;
    find(&mut change, &caller, id).await?;
    let job = Job::find(&mut change, job).await?;
    if !job.has_ended {
        let why = "This print job is still running. Put it in a collection once it has ended.";
        return Err(forbidden(why));
    }
    let linked = sqlx::query_scalar!(
        "SELECT id FROM request_print_job WHERE print_job_id = ?",
        job.id
    )
    .fetch_optional(&mut *change)
    .await?;
    if linked.is_some() {
        let why = "This print job belongs to a request, so it is in its request's collection, not \
                   one of its own.";
        return Err(forbidden(why));
    }
    let now = change.now.stored();
    sqlx::query!(
        "INSERT INTO collection_print_job (print_job_id, collection_id, put_in_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (print_job_id) DO UPDATE SET collection_id = ?2, put_in_at = ?3
         WHERE collection_id <> ?2",
        job.id,
        id,
        now
    )
    .execute(&mut *change)
    .await?;
    // It is the owner's use now.
    sqlx::query!(
        "UPDATE print_job SET person_id = NULL, person_by_id = ?, person_at = ?
         WHERE id = ? AND person_id IS NOT NULL",
        user,
        now,
        job.id
    )
    .execute(&mut *change)
    .await?;
    saved(change, &caller, id).await
}

/// `DELETE /api/v1/collections/{id}/print-jobs/{job}`: it belongs to nobody again.
pub async fn take_job_out(
    Collects { caller, .. }: Collects,
    State(app): State<App>,
    uri: Uri,
) -> Shown {
    let (id, job) = job_in_path(&caller, &uri)?;
    let mut change = Change::start(&app).await?;
    find(&mut change, &caller, id).await?;
    let job = Job::find(&mut change, job).await?;
    let taken = sqlx::query!(
        "DELETE FROM collection_print_job WHERE print_job_id = ? AND collection_id = ?",
        job.id,
        id
    )
    .execute(&mut *change)
    .await?;
    if taken.rows_affected() == 0 {
        return Err(NO_SUCH_JOB);
    }
    saved(change, &caller, id).await
}

/// `PUT /api/v1/requests/{id}/collection`: put a request in a collection, move it there, or with
/// null take it out.
pub async fn put_request_in(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Collects { caller, .. },
        mut fields,
    }: Sent<Collects>,
) -> Answer {
    let id = fields.of_path(number_before_last("request_id", &uri));
    let to = fields.required("collection_id", |value| match value {
        Value::Null => Ok(None),
        value => number(value).map(Some),
    });
    let (id, to) = fields.finish(|| Some((id?, to?)))?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    place(&mut change, &caller, &request, to).await?;
    answer(change.finish().await?, &app, settings, &caller, id).await
}

/// The collection, if the caller may see it.
async fn find(
    database: &mut SqliteConnection,
    caller: &Caller,
    id: i64,
) -> Result<Collection, Failure> {
    let found = Collection::find(database, id).await?;
    let found = found.filter(|it| may_see_collection(caller, it.owner_id));
    found.ok_or(NO_SUCH_COLLECTION)
}

/// The collection and the print job in the path. Only Editors and Admins put print jobs in
/// collections, and they are told so before anything is looked up.
fn job_in_path(caller: &Caller, uri: &Uri) -> Result<(i64, i64), Failure> {
    let mut query = Query::parse("");
    let id = query.of_path(number_before_two("collection_id", uri));
    let job = query.of_path(number_in_path("job_id", uri));
    let found = query.finish(|| Some((id?, job?)))?;
    if !runs_printing(caller) {
        return Err(forbidden(
            "Only an Editor or Admin puts print jobs in collections.",
        ));
    }
    Ok(found)
}

/// Whose collections the caller sees: None for all of them.
fn seen_by(caller: &Caller, user: i64) -> Option<i64> {
    (!runs_printing(caller)).then_some(user)
}

/// The name without the spaces around it, if it is one.
fn check_name(name: &str) -> Result<String, Failure> {
    let name = without_spaces(name);
    if name.is_empty() {
        return Err(Failure::InForm(vec![(
            "name",
            "Give the collection a name.",
        )]));
    }
    Ok(name.to_owned())
}

/// Who already has a collection of that name, whatever its case, other than `but`: its owner's ID
/// and name. Collections of nobody may have one name.
async fn taken_by(
    database: &mut SqliteConnection,
    owner: Option<i64>,
    name: &str,
    but: Option<i64>,
) -> Result<Option<(i64, String)>, Failure> {
    let Some(owner) = owner else {
        return Ok(None);
    };
    let key = name.to_lowercase();
    let found = sqlx::query!(
        r#"SELECT user.id AS "id!", username FROM collection JOIN user ON user.id = owner_id
           WHERE owner_id = ?1 AND lower(name) = ?2 AND (?3 IS NULL OR collection.id <> ?3)
           LIMIT 1"#,
        owner,
        key,
        but
    )
    .fetch_optional(database)
    .await?;
    Ok(found.map(|it| (it.id, it.username)))
}

/// How a name taken is told: to the owner as theirs.
fn whose((owner, username): (i64, String), by: i64) -> String {
    if owner == by {
        "You already have".to_owned()
    } else {
        format!("{username} already has")
    }
}

/// Save a change to a collection, and answer with it.
async fn saved(change: Change, caller: &Caller, id: i64) -> Shown {
    let mut database = change.finish().await?;
    let found = Collection::find(&mut database, id)
        .await?
        .ok_or(NO_SUCH_COLLECTION)?;
    let detail = detail_of(&mut database, caller, found).await?;
    database.commit().await?;
    Ok(Json(detail))
}
