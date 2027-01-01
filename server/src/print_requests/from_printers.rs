//! What the print jobs that the printers report do to requests (`printer/`), in the transaction in
//! which a printer's report is saved (ADR-0020).
//!
//! - A job that starts on a printer where a request is marked next to print belongs to that
//!   request, in its current attempt. A Queued request, or one waiting on filament, is then
//!   Printing.
//! - When a job of a Printing request ends, what it used is estimated, a finished job takes its
//!   share of the holds, and the request goes where its jobs put it (`settle.rs`). A failed job
//!   never fails the request.
//!
//! The requester is told of the moves once the transaction is saved: of the first to Printing in
//! an attempt, and of Done.

use sqlx::SqliteConnection;

use super::estimate::estimate;
use super::notices::{self, Moved};
use super::pipeline::move_on;
use super::print_jobs::progress;
use super::request::PrintRequest;
use super::settle::{settle, was_printing};
use super::shares;
use super::status::Status;
use crate::answers::Failure;
use crate::app::App;
use crate::print_jobs::JobResult;
use crate::stock::Change;

/// The moves that the requesters are told of, once they are saved.
#[must_use]
pub struct PrinterMoves(Vec<(PrintRequest, Moved)>);

impl PrinterMoves {
    pub async fn tell(self, app: &App) {
        for (request, moved) in &self.0 {
            notices::moved(app, request, moved).await;
        }
    }
}

struct Job {
    id: i64,
    printer_id: Option<i64>,
    printer_name: String,
    result: Option<JobResult>,
    has_ended: bool,
}

struct Link {
    id: i64,
    request_id: i64,
    attempt: i64,
}

/// React to these jobs, which started or ended, in that order.
pub async fn print_jobs_changed(
    change: &mut Change,
    jobs: &[i64],
) -> Result<PrinterMoves, Failure> {
    let mut told = Vec::new();
    for &job in jobs {
        let found = sqlx::query_as!(
            Job,
            r#"SELECT id AS "id!", printer_id, printer_name, result AS "result: JobResult",
                      ended_at IS NOT NULL AS "has_ended!: bool"
               FROM print_job WHERE id = ?"#,
            job
        )
        .fetch_optional(&mut **change)
        .await?;
        let Some(job) = found else { continue };
        let link = sqlx::query_as!(
            Link,
            r#"SELECT id AS "id!", request_id, attempt FROM request_print_job
               WHERE print_job_id = ?"#,
            job.id
        )
        .fetch_optional(&mut **change)
        .await?;
        let moved = match (link, job.has_ended) {
            (None, false) => started(change, &job).await?,
            (Some(link), true) => {
                // While the shares are as they were before the job: the estimate is its share.
                estimate(change, job.id).await?;
                ended(change, &job, &link).await?
            }
            _ => None,
        };
        told.extend(moved);
    }
    Ok(PrinterMoves(told))
}

/// Link a job that started on a printer to the request marked there, and move it to Printing.
async fn started(change: &mut Change, job: &Job) -> Result<Option<(PrintRequest, Moved)>, Failure> {
    let Some(printer) = job.printer_id else {
        return Ok(None);
    };
    let Some(request) = marked_on(change, printer).await? else {
        return Ok(None);
    };
    sqlx::query!(
        "INSERT INTO request_print_job (print_job_id, request_id, attempt) VALUES (?, ?, ?)",
        job.id,
        request.id,
        request.attempt
    )
    .execute(&mut **change)
    .await?;
    if !matches!(request.status, Status::Queued | Status::WaitingOnFilament) {
        return Ok(None);
    }
    let is_first = !was_printing(change, request.id).await?;
    let (from, now) = (request.status, change.now);
    let to = Status::Printing;
    move_on(change, request.id, from, to, now, Some(&job.printer_name)).await?;
    Ok(is_first.then(|| (request, Moved::by_itself(to))))
}

async fn marked_on(
    database: &mut SqliteConnection,
    printer: i64,
) -> Result<Option<PrintRequest>, Failure> {
    let marked = sqlx::query_scalar!(
        "SELECT request_id FROM next_to_print WHERE printer_id = ?",
        printer
    )
    .fetch_optional(&mut *database)
    .await?;
    match marked {
        Some(request) => PrintRequest::read(database, request).await,
        None => Ok(None),
    }
}

/// Move a Printing request on after one of the jobs of its current attempt ended.
async fn ended(
    change: &mut Change,
    job: &Job,
    link: &Link,
) -> Result<Option<(PrintRequest, Moved)>, Failure> {
    let Some(request) = PrintRequest::read(change, link.request_id).await? else {
        return Ok(None);
    };
    if request.status != Status::Printing || link.attempt != request.attempt {
        return Ok(None);
    }
    if job.result == Some(JobResult::Finished) {
        // Over the jobs that were still to print before this one.
        let progress = progress(change, &request).await?;
        let finished = progress.map_or(0, |progress| progress.finished);
        let jobs_left = request.job_count - finished + 1;
        shares::take(change, request.id, link.id, jobs_left).await?;
    }
    let moved = settle(change, &request, Some(&job.printer_name)).await?;
    Ok(moved.map(|moved| (request, moved)))
}
