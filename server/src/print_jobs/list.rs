//! The print jobs for the Printer page, for Editors and Admins, and whose use a job of no request
//! is (GLOSSARY.md: Unassigned, ADR-0029).
//!
//! A job of a request is its requester's use, and one put in a collection its owner's. Any other
//! may get a person by hand, which says who set it and when. Collections are for people, so a
//! token sees none.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::{StatusCode, Uri};
use serde::Serialize;
use sqlx::SqliteConnection;

use super::JobResult;
use super::used::{Slot, slots};
use crate::answers::Failure;
use crate::app::App;
use crate::callers::Editor;
use crate::json::Json as Value;
use crate::print_requests::{JobCollection, JobRequest, collections_of_jobs, requests_of_jobs};
use crate::query::{Query, number_before_last};
use crate::sent::Sent;
use crate::times::Time;
use crate::values::number;

const NO_SUCH_JOB: Failure = Failure::NotFound("no such print job");

#[derive(Serialize)]
pub struct Job {
    id: i64,
    /// None once the printer is removed.
    printer_id: Option<i64>,
    /// As the printer was named then.
    printer_name: String,
    name: Option<String>,
    started_at: Time,
    ended_at: Option<Time>,
    /// None while it runs.
    result: Option<JobResult>,
    /// Somebody corrected it.
    result_corrected: bool,
    /// The AMS slots that it used.
    slots: Vec<Slot>,
    request: Option<JobRequest>,
    person: Option<Person>,
    /// Where it was put in directly. Always None for a token.
    collection: Option<JobCollection>,
}

/// Whose use a job of no request is, set by hand.
#[derive(Serialize)]
struct Person {
    user_id: i64,
    username: String,
    /// None once their account is gone.
    set_by: Option<String>,
    set_at: Time,
}

/// `GET /api/v1/print-jobs`: the newest first, of every printer or of one.
pub async fn list_print_jobs(
    Editor(caller): Editor,
    State(app): State<App>,
    RawQuery(query): RawQuery,
) -> Result<Json<Vec<Job>>, Failure> {
    let mut query = Query::parse(&query.unwrap_or_default());
    let printer = query.number("printer_id");
    let limit = query.number_between("limit", 1, 200, 50);
    query.check()?;

    let mut database = app.database.connections().begin().await?;
    let ids = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM print_job WHERE ?1 IS NULL OR printer_id = ?1
           ORDER BY started_at DESC, id DESC LIMIT ?2"#,
        printer,
        limit
    )
    .fetch_all(&mut *database)
    .await?;
    let mut requests = requests_of_jobs(&mut database, &ids).await?;
    let mut collections = if caller.user_id().is_some() {
        collections_of_jobs(&mut database, &ids).await?
    } else {
        HashMap::new()
    };
    let mut jobs = read(&mut database, &ids).await?;
    database.commit().await?;
    for job in &mut jobs {
        job.request = requests.remove(&job.id);
        job.collection = collections.remove(&job.id);
    }
    Ok(Json(jobs))
}

/// `GET /api/v1/print-jobs/people`: who can be a job's person, by name.
pub async fn list_people(
    Editor(_): Editor,
    State(app): State<App>,
) -> Result<Json<Vec<Choice>>, Failure> {
    let people = sqlx::query_as!(
        Choice,
        r#"SELECT id AS "id!", username FROM user WHERE disabled_at IS NULL ORDER BY username"#
    )
    .fetch_all(app.database.connections())
    .await?;
    Ok(Json(people))
}

#[derive(Serialize)]
pub struct Choice {
    id: i64,
    username: String,
}

/// `PUT /api/v1/print-jobs/{job}/person`: set the person of a job of nobody's, or with null clear
/// it.
pub async fn set_person(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: Editor(caller),
        mut fields,
    }: Sent<Editor>,
) -> Result<Json<Job>, Failure> {
    // Who did it is kept, so a token, which acts for nobody, may not.
    let by = caller.user_id().ok_or(Failure::OnlySignedIn)?;
    let id = fields.of_path(number_before_last("job_id", &uri));
    let person = fields.required("user_id", |value| match value {
        Value::Null => Ok(None),
        value => number(value).map(Some),
    });
    let (id, person) = fields.finish(|| Some((id?, person?)))?;

    let mut database = app.database.write().await?;
    let found = sqlx::query_scalar!(r#"SELECT id AS "id!" FROM print_job WHERE id = ?"#, id)
        .fetch_optional(&mut *database)
        .await?;
    let id = found.ok_or(NO_SUCH_JOB)?;
    if !requests_of_jobs(&mut database, &[id]).await?.is_empty() {
        let why = "the print job is linked to a print request, so it is its requester's";
        return Err(Failure::Refused(StatusCode::CONFLICT, why));
    }
    if !collections_of_jobs(&mut database, &[id]).await?.is_empty() {
        let why = "the print job is in a collection, so it is the collection owner's";
        return Err(Failure::Refused(StatusCode::CONFLICT, why));
    }
    if let Some(person) = person {
        let found = sqlx::query_scalar!(
            "SELECT id FROM user WHERE id = ? AND disabled_at IS NULL",
            person
        )
        .fetch_optional(&mut *database)
        .await?;
        if found.is_none() {
            let why = "Choose an account that isn't disabled.";
            return Err(Failure::InForm(vec![("user_id", why)]));
        }
    }
    let now = app.now().stored();
    sqlx::query!(
        "UPDATE print_job SET person_id = ?, person_by_id = ?, person_at = ? WHERE id = ?",
        person,
        by,
        now,
        id
    )
    .execute(&mut *database)
    .await?;
    let job = read(&mut database, &[id]).await?.pop().ok_or(NO_SUCH_JOB)?;
    database.commit().await?;
    Ok(Json(job))
}

/// These jobs, in this order, without their request and collection.
async fn read(database: &mut SqliteConnection, ids: &[i64]) -> Result<Vec<Job>, Failure> {
    let ids_json = serde_json::json!(ids).to_string();
    let rows = sqlx::query!(
        r#"SELECT print_job.id AS "id!", printer_id, printer_name, name,
                  started_at AS "started_at: Time", ended_at AS "ended_at: Time",
                  result AS "result: JobResult", result_corrected AS "result_corrected: bool",
                  person_id, person.username AS "person?", person_by.username AS "set_by?",
                  person_at AS "person_at: Time"
           FROM print_job
           LEFT JOIN user AS person ON person.id = person_id
           LEFT JOIN user AS person_by ON person_by.id = person_by_id
           WHERE print_job.id IN (SELECT value FROM json_each(?))"#,
        ids_json
    )
    .fetch_all(&mut *database)
    .await?;
    let mut slots = slots(database, ids).await?;
    let mut by_id: HashMap<i64, Job> = HashMap::new();
    for row in rows {
        let person = match (row.person_id, row.person, row.person_at) {
            (Some(user_id), Some(username), Some(set_at)) => Some(Person {
                user_id,
                username,
                set_by: row.set_by,
                set_at,
            }),
            _ => None,
        };
        let job = Job {
            id: row.id,
            printer_id: row.printer_id,
            printer_name: row.printer_name,
            name: row.name,
            started_at: row.started_at,
            ended_at: row.ended_at,
            result: row.result,
            result_corrected: row.result_corrected,
            slots: slots.remove(&row.id).unwrap_or_default(),
            request: None,
            person,
            collection: None,
        };
        by_id.insert(row.id, job);
    }
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}
