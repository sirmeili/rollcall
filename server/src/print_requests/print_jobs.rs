//! The print jobs of a request: how far they are, what each used, and what that cost.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::SqliteConnection;

use super::request::PrintRequest;
use crate::answers::Failure;
use crate::print_jobs::{SpoolUse, spools_used};
use crate::stats::{Cost, Tally, job_costs};
use crate::times::Time;

/// How far the print jobs of the current attempt are.
#[derive(Serialize)]
pub struct Progress {
    pub finished: i64,
    pub failed: i64,
    /// How many must finish.
    pub job_count: i64,
}

/// None: there is none yet.
pub async fn progress(
    database: &mut SqliteConnection,
    request: &PrintRequest,
) -> Result<Option<Progress>, Failure> {
    let row = sqlx::query!(
        r#"SELECT count(*) AS "jobs!: i64",
                  count(*) FILTER (WHERE result = 'finished') AS "finished!: i64",
                  count(*) FILTER (WHERE result = 'failed') AS "failed!: i64"
           FROM request_print_job JOIN print_job ON print_job.id = print_job_id
           WHERE request_id = ? AND attempt = ?"#,
        request.id,
        request.attempt
    )
    .fetch_one(database)
    .await?;
    Ok((row.jobs > 0).then_some(Progress {
        finished: row.finished,
        failed: row.failed,
        job_count: request.job_count,
    }))
}

#[derive(Serialize)]
pub struct Attempt {
    attempt: i64,
    /// The newest first.
    jobs: Vec<Job>,
}

#[derive(Serialize)]
struct Job {
    id: i64,
    name: Option<String>,
    /// The printer's name when it ran.
    printer_name: String,
    started_at: Time,
    ended_at: Option<Time>,
    /// finished, failed or end_not_seen. None: it is still running.
    result: Option<String>,
    /// Somebody corrected the result.
    result_corrected: bool,
    /// What it used of each spool. None for a caller who doesn't run the printing.
    usage: Option<Vec<SpoolUse>>,
    /// None: it is still running.
    filament_cost: Option<Cost>,
}

/// The jobs of every attempt, the current one first, and what they cost together. That is None
/// until one has ended.
pub async fn read(
    database: &mut SqliteConnection,
    request: &PrintRequest,
    sees_usage: bool,
) -> Result<(Vec<Attempt>, Option<Cost>), Failure> {
    let rows = sqlx::query!(
        r#"SELECT attempt, print_job.id AS "id!", name, printer_name,
                  started_at AS "started_at: Time", ended_at AS "ended_at: Time", result,
                  result_corrected AS "result_corrected: bool"
           FROM request_print_job AS link JOIN print_job ON print_job.id = print_job_id
           WHERE request_id = ? ORDER BY link.id DESC"#,
        request.id
    )
    .fetch_all(&mut *database)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|row| row.id).collect();
    let costs = job_costs(database, &ids).await?;
    let mut usage = if sees_usage {
        spools_used(database, &ids).await?
    } else {
        HashMap::new()
    };

    let mut attempts: Vec<Attempt> = (1..=request.attempt)
        .rev()
        .map(|attempt| Attempt {
            attempt,
            jobs: Vec::new(),
        })
        .collect();
    let mut total: Option<Tally> = None;
    for row in rows {
        let cost = costs.get(&row.id);
        if let Some(cost) = cost {
            total.get_or_insert_default().add(cost);
        }
        let attempt = attempts.iter_mut().find(|it| it.attempt == row.attempt);
        let Some(attempt) = attempt else { continue };
        attempt.jobs.push(Job {
            id: row.id,
            name: row.name,
            printer_name: row.printer_name,
            started_at: row.started_at,
            ended_at: row.ended_at,
            result: row.result,
            result_corrected: row.result_corrected,
            usage: sees_usage.then(|| usage.remove(&row.id).unwrap_or_default()),
            filament_cost: cost.map(Tally::cost),
        });
    }
    Ok((attempts, total.map(|total| total.cost())))
}
