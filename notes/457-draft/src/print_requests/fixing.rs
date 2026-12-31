//! What Editors and Admins fix about print jobs, when the printer didn't tell it right or the
//! server couldn't know: which request a job was for, how it ended, and what it used.
//!
//! A request that is over is never opened again, so its jobs stay as they are. So do those of an
//! earlier attempt.

use axum::Json;
use axum::extract::{RawQuery, State};
use axum::http::{StatusCode, Uri};
use sqlx::SqliteConnection;

use super::collections::take_job_out_of_any;
use super::detail::{Answer, answer};
use super::estimate::estimate;
use super::gates::{RunsPrinting, forbidden};
use super::history::{self, Entry, Kind, Who};
use super::notices::{self, Moved};
use super::pipeline::check_seen;
use super::request::{PrintRequest, touch};
use super::settle::{Link, count_job, settle};
use super::shares;
use super::status::Status;
use crate::answers::Failure;
use crate::app::App;
use crate::catalog::CatalogSettings;
use crate::fields::choice;
use crate::print_jobs::{JobResult, SpoolUse, set_by_hand, spools_used};
use crate::query::{Query, number_before_last, number_before_two, number_in_path};
use crate::sent::Sent;
use crate::stock::Change;
use crate::values::number;

pub const NO_SUCH_JOB: Failure = Failure::NotFound("no such print job");

/// A print job, as far as fixing it needs.
pub struct Job {
    pub id: i64,
    pub printer: String,
    pub result: Option<JobResult>,
    pub has_ended: bool,
}

impl Job {
    pub async fn find(database: &mut SqliteConnection, id: i64) -> Result<Self, Failure> {
        let found = sqlx::query_as!(
            Self,
            r#"SELECT id AS "id!", printer_name AS printer, result AS "result: JobResult",
                      ended_at IS NOT NULL AS "has_ended!: bool"
               FROM print_job WHERE id = ?"#,
            id
        )
        .fetch_optional(database)
        .await?;
        found.ok_or(NO_SUCH_JOB)
    }

    fn check_ended(&self) -> Result<(), Failure> {
        if self.has_ended {
            Ok(())
        } else {
            let why = "This print job is still running. Fix it once it has ended.";
            Err(forbidden(why))
        }
    }
}

/// The request that a job belongs to.
struct Linked {
    link: Link,
    request: i64,
    attempt: i64,
}

async fn linked(database: &mut SqliteConnection, job: i64) -> Result<Option<Linked>, Failure> {
    let found = sqlx::query!(
        r#"SELECT id AS "id!", request_id, attempt FROM request_print_job
           WHERE print_job_id = ?"#,
        job
    )
    .fetch_optional(database)
    .await?;
    Ok(found.map(|found| Linked {
        link: Link { id: found.id, job },
        request: found.request_id,
        attempt: found.attempt,
    }))
}

/// `POST /api/v1/requests/{id}/print-jobs`: link a job that belongs to no request. It counts as
/// if it had been linked when it started.
pub async fn link_job(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: RunsPrinting(caller),
        mut fields,
    }: Sent<RunsPrinting>,
) -> Answer {
    let id = fields.of_path(number_before_last("request_id", &uri));
    let seen = fields.required("from_status", choice);
    let job = fields.required("print_job_id", number);
    let (id, seen, job) = fields.finish(|| Some((id?, seen?, job?)))?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    check_seen(&request, seen)?;
    if !matches!(request.status, Status::Queued | Status::WaitingOnFilament) {
        return Err(forbidden(
            "A print job can be linked only to a Queued request, or one waiting on filament.",
        ));
    }
    let job = Job::find(&mut change, job).await?;
    if linked(&mut change, job.id).await?.is_some() {
        let why = "This print job already belongs to a request. Reload to see it.";
        return Err(Failure::Refused(StatusCode::CONFLICT, why));
    }
    // It is now in the collection of its request.
    take_job_out_of_any(&mut change, job.id).await?;
    let link = sqlx::query!(
        "INSERT INTO request_print_job (print_job_id, request_id, attempt) VALUES (?, ?, ?)",
        job.id,
        id,
        request.attempt
    )
    .execute(&mut *change)
    .await?
    .last_insert_rowid();
    let entry = Entry {
        to: Some(job.id.to_string()),
        ..Entry::default()
    };
    let who = Who::of(&caller);
    record(&mut change, id, Kind::JobLinked, &job, who, entry).await?;
    let link = Link {
        id: link,
        job: job.id,
    };
    let moved = count_job(&mut change, &request, &link, job.result, None).await?;

    let shown = answer(change.finish().await?, &app, settings, &caller, id).await?;
    tell(&app, &request, moved).await;
    Ok(shown)
}

/// `DELETE /api/v1/requests/{id}/print-jobs/{job}`: the job was for something else. The request
/// gets back what the job took.
pub async fn unlink_job(
    RunsPrinting(caller): RunsPrinting,
    State(app): State<App>,
    uri: Uri,
    RawQuery(query): RawQuery,
) -> Answer {
    let mut query = Query::parse(&query.unwrap_or_default());
    let id = query.of_path(number_before_two("request_id", &uri));
    let job = query.of_path(number_in_path("job_id", &uri));
    let seen = query.required_choice("from_status");
    let (id, job, seen) = query.finish(|| Some((id?, job?, seen?)))?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    check_seen(&request, seen)?;
    let job = Job::find(&mut change, job).await?;
    let linked = linked(&mut change, job.id).await?;
    let linked = linked.filter(|it| it.request == id).ok_or(NO_SUCH_JOB)?;
    check_open(&request, &linked)?;
    shares::give_back(&mut change, linked.link.id).await?;
    sqlx::query!(
        "DELETE FROM request_print_job WHERE id = ?",
        linked.link.id
    )
    .execute(&mut *change)
    .await?;
    let entry = Entry {
        to: Some(job.id.to_string()),
        ..Entry::default()
    };
    let who = Who::of(&caller);
    record(&mut change, id, Kind::JobUnlinked, &job, who, entry).await?;
    // It has none any more.
    estimate(&mut change, job.id).await?;
    // The requester isn't told where the request goes.
    settle(&mut change, &request, None).await?;
    answer(change.finish().await?, &app, settings, &caller, id).await
}

/// `PUT /api/v1/print-jobs/{job}/result`: say how a job really ended.
pub async fn correct_result(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: RunsPrinting(caller),
        mut fields,
    }: Sent<RunsPrinting>,
) -> Result<StatusCode, Failure> {
    let id = fields.of_path(number_before_last("job_id", &uri));
    let result = fields.required("result", choice);
    let (id, result) = fields.finish(|| Some((id?, result?)))?;

    if result == JobResult::EndNotSeen {
        let why = "Choose finished or failed.";
        return Err(Failure::InForm(vec![("result", why)]));
    }
    let mut change = Change::start(&app).await?;
    let job = Job::find(&mut change, id).await?;
    job.check_ended()?;
    let of_request = match linked(&mut change, id).await? {
        Some(linked) => {
            let request = PrintRequest::find(&mut change, &caller, linked.request).await?;
            check_open(&request, &linked)?;
            Some((request, linked.link))
        }
        None => None,
    };
    if job.result == Some(result) {
        return Ok(StatusCode::NO_CONTENT);
    }
    sqlx::query!(
        "UPDATE print_job SET result = ?, result_corrected = 1 WHERE id = ?",
        result,
        id
    )
    .execute(&mut *change)
    .await?;
    let Some((request, link)) = of_request else {
        change.commit().await?;
        return Ok(StatusCode::NO_CONTENT);
    };
    let before = job.result.map_or("", JobResult::name);
    let entry = Entry {
        from: Some(before.to_owned()),
        to: Some(result.name().to_owned()),
        ..Entry::default()
    };
    let (kind, who) = (Kind::ResultCorrected, Who::of(&caller));
    record(&mut change, request.id, kind, &job, who, entry).await?;
    let moved = count_job(&mut change, &request, &link, Some(result), None).await?;
    change.commit().await?;
    tell(&app, &request, moved).await;
    Ok(StatusCode::NO_CONTENT)
}

/// `PUT /api/v1/print-jobs/{job}/usage/{spool}`: set by hand what a job used of a spool. The
/// answer is what it used of each.
pub async fn correct_usage(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: RunsPrinting(caller),
        mut fields,
    }: Sent<RunsPrinting>,
) -> Result<Json<Vec<SpoolUse>>, Failure> {
    let id = fields.of_path(number_before_two("job_id", &uri));
    let spool = fields.number_in_path("spool_id", &uri);
    let grams = fields.required("grams", number);
    let (id, spool, grams) = fields.finish(|| Some((id?, spool?, grams?)))?;

    let mut change = Change::start(&app).await?;
    let job = Job::find(&mut change, id).await?;
    let slot = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM print_job_slot WHERE print_job_id = ? AND spool_id = ?
           ORDER BY ams_index, tray_index LIMIT 1"#,
        id,
        spool
    )
    .fetch_optional(&mut *change)
    .await?;
    let slot = slot.ok_or(Failure::NotFound("the print job didn't use that spool"))?;
    job.check_ended()?;
    if !(0..=10_000).contains(&grams) {
        return Err(Failure::InForm(vec![("grams", "Give 0 to 10,000 g.")]));
    }
    set_by_hand(&mut change, id, slot, grams, caller.user_id()).await?;
    let mut database = change.finish().await?;
    let used = spools_used(&mut database, &[id]).await?.remove(&id);
    database.commit().await?;
    Ok(Json(used.unwrap_or_default()))
}

/// Whether the jobs of a request can still be changed.
fn check_open(request: &PrintRequest, linked: &Linked) -> Result<(), Failure> {
    if !matches!(
        request.status,
        Status::Queued | Status::WaitingOnFilament | Status::Printing
    ) {
        let why = "This request is closed, so its print jobs can't be changed.";
        return Err(forbidden(why));
    }
    if linked.attempt != request.attempt {
        let why = "This print job belongs to an earlier attempt, so it can't be changed.";
        return Err(forbidden(why));
    }
    Ok(())
}

/// Write in the request's history what was done with a job.
async fn record(
    change: &mut Change,
    request: i64,
    kind: Kind,
    job: &Job,
    who: Who,
    entry: Entry,
) -> Result<(), Failure> {
    let now = change.now;
    let entry = Entry {
        printer: Some(job.printer.clone()),
        ..entry
    };
    history::add(change, request, kind, who, now, entry).await?;
    touch(change, request, now).await
}

async fn tell(app: &App, request: &PrintRequest, moved: Option<Moved>) {
    if let Some(moved) = moved {
        notices::moved(app, request, &moved).await;
    }
}
