//! The estimate of what a request's print job used of each spool.
//!
//! It is the job's share of what is held of the spool's product (`shares.rs`), whichever spool of
//! it is held. If the job used several spools of the product, each used as much. A job that
//! didn't finish used as much of that as it had printed. If nobody knows how much that was, or
//! nothing of the product is held, there is no estimate.
//!
//! The Python server has the same in `print_requests/usage.py`, for the jobs that the printers
//! report. A change to one is made in both.

use std::collections::HashMap;

use super::shares;
use crate::answers::Failure;
use crate::print_jobs::{JobResult, set_estimates};
use crate::stats::rounded;
use crate::stock::Change;

/// Work out a job's estimates again, after it ended, was linked or unlinked, or its result was
/// corrected. Do it before the job takes its share, or gives it back.
pub async fn estimate(change: &mut Change, job: i64) -> Result<(), Failure> {
    let found = sqlx::query!(
        r#"SELECT ended_at IS NOT NULL AS "has_ended!: bool", result AS "result: JobResult",
                  progress_pct, link.request_id AS "request?",
                  job_count - (
                      SELECT count(*) FROM request_print_job AS other
                      JOIN print_job AS other_job ON other_job.id = other.print_job_id
                      WHERE other.request_id = link.request_id AND other.attempt = link.attempt
                        AND other.id <> link.id AND other_job.result = 'finished'
                  ) AS "jobs_left: i64"
           FROM print_job
           LEFT JOIN request_print_job AS link ON link.print_job_id = print_job.id
           LEFT JOIN print_request ON print_request.id = link.request_id
           WHERE print_job.id = ?"#,
        job
    )
    .fetch_one(&mut **change)
    .await?;
    if !found.has_ended {
        return Ok(());
    }
    let printed = match (found.result, found.progress_pct) {
        (Some(JobResult::Finished), _) => Some(1.0),
        (_, Some(percent)) => Some(percent as f64 / 100.0),
        _ => None,
    };
    let mut estimates = HashMap::new();
    if let (Some(request), Some(printed)) = (found.request, printed) {
        let shares = shares::by_product(change, request, found.jobs_left.unwrap_or(1)).await?;
        let slots = sqlx::query!(
            r#"SELECT slot.id AS "id!", product_id FROM print_job_slot AS slot
               JOIN spool ON spool.id = spool_id WHERE print_job_id = ?"#,
            job
        )
        .fetch_all(&mut **change)
        .await?;
        for slot in &slots {
            if let Some(share) = shares.get(&slot.product_id) {
                let alike = slots.iter().filter(|it| it.product_id == slot.product_id);
                let grams = *share as f64 * printed / alike.count() as f64;
                estimates.insert(slot.id, rounded(grams));
            }
        }
    }
    set_estimates(change, job, &estimates).await
}
