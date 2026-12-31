//! Where a request goes when something about its print jobs changed.
//!
//! - When as many have finished as the job count says, it is Done.
//! - While one runs, it is Printing.
//! - Between two of them, it is Queued if it holds all it still needs, and else it waits for
//!   filament. It stays marked as next to print.
//!
//! The server makes these moves by itself. The requester is told when the request is Done, and
//! when it is Printing for the first time since it was last sent back to be printed anew.
//!
//! The Python server has the same in `print_requests/printing.py`, for the jobs that the printers
//! report. A change to one is made in both.

use super::estimate::estimate;
use super::notices::Moved;
use super::pipeline::{move_on, move_to_done};
use super::print_jobs::progress;
use super::reaction::between_jobs;
use super::request::PrintRequest;
use super::shares;
use super::status::Status;
use crate::answers::Failure;
use crate::print_jobs::JobResult;
use crate::stock::Change;

/// What links a print job to a request.
pub struct Link {
    pub id: i64,
    pub job: i64,
}

/// Do all that follows from how a job ended, or that it runs. The job belongs to the current
/// attempt of the request, which is still being printed.
///
/// This estimates what the job used, gives back what it took before, takes its share if it
/// finished, and moves the request. It is all in the transaction of the change. `printer` is the
/// name of the printer that said so, for the history. None: a person did.
///
/// Tell the requester of the move that this returns once the change is saved (`notices::moved`).
/// None: there is nothing to tell.
pub async fn count_job(
    change: &mut Change,
    request: &PrintRequest,
    link: &Link,
    result: Option<JobResult>,
    printer: Option<&str>,
) -> Result<Option<Moved>, Failure> {
    // First, because the estimate is the share of what is held now.
    estimate(change, link.job).await?;
    shares::give_back(change, link.id).await?;
    if result == Some(JobResult::Finished) {
        let progress = progress(change, request).await?;
        let finished = progress.map_or(0, |progress| progress.finished);
        let jobs_left = request.job_count - finished + 1;
        shares::take(change, request.id, link.id, jobs_left).await?;
    }
    settle(change, request, printer).await
}

/// Move the request to where its print jobs put it. Returns the move, if the requester is told.
pub async fn settle(
    change: &mut Change,
    request: &PrintRequest,
    printer: Option<&str>,
) -> Result<Option<Moved>, Failure> {
    let progress = progress(change, request).await?;
    let finished = progress.map_or(0, |progress| progress.finished);
    if finished >= request.job_count {
        move_to_done(change, request, printer).await?;
        return Ok(Some(Moved::by_itself(Status::Done)));
    }
    let now = change.now;
    let runs = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT * FROM request_print_job JOIN print_job ON print_job.id = print_job_id
               WHERE request_id = ? AND attempt = ? AND ended_at IS NULL) AS "runs!: bool""#,
        request.id,
        request.attempt
    )
    .fetch_one(&mut **change)
    .await?;
    if runs {
        if request.status == Status::Printing {
            return Ok(None);
        }
        let is_first = !was_printing(change, request.id).await?;
        let (from, to) = (request.status, Status::Printing);
        move_on(change, request.id, from, to, now, printer).await?;
        return Ok(is_first.then(|| Moved::by_itself(to)));
    }
    let to = between_jobs(change, request.id, now).await?;
    if to != request.status {
        move_on(change, request.id, request.status, to, now, printer).await?;
    }
    Ok(None)
}

/// Whether the request was Printing before in its current attempt.
async fn was_printing(change: &mut Change, request: i64) -> Result<bool, Failure> {
    let was = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT * FROM request_history
               WHERE request_id = ?1 AND kind = 'status_changed' AND to_value = 'printing'
                 AND id > coalesce((
                     SELECT max(id) FROM request_history
                     WHERE request_id = ?1 AND kind = 'status_changed' AND from_value = 'failed'
                       AND to_value IN ('queued', 'waiting_on_filament')), 0)
           ) AS "was!: bool""#,
        request
    )
    .fetch_one(&mut **change)
    .await?;
    Ok(was)
}
