//! What the print jobs' and the printers' own routes show of print requests: the request that each
//! job belongs to, the collection that it was put in directly, and the request marked next to print
//! on each printer. They name none of these (ADR-0014), so they ask here (ADR-0020).

use std::collections::HashMap;

use serde::Serialize;
use serde_json::json;
use sqlx::SqliteConnection;

use super::print_jobs::Progress;
use super::status::Status;
use crate::answers::Failure;

/// The request that a print job belongs to. The routes that show it are for Editors and Admins,
/// who see every request.
#[derive(Serialize)]
pub struct JobRequest {
    pub id: i64,
    pub title: String,
    status: Status,
    /// How far its current attempt is. None: it has no print job yet.
    pub progress: Option<Progress>,
    /// For Home Assistant's request sensor: the requester's username, and `urgent`, `normal` or
    /// `no_rush`. The print jobs' routes don't show them.
    #[serde(skip)]
    pub requester: String,
    #[serde(skip)]
    pub priority: String,
}

/// The request of each of these jobs, by job. A job of none isn't there.
pub async fn requests_of_jobs(
    database: &mut SqliteConnection,
    jobs: &[i64],
) -> Result<HashMap<i64, JobRequest>, Failure> {
    let jobs = json!(jobs).to_string();
    let rows = sqlx::query!(
        r#"WITH requests AS (
               SELECT print_request.*, 1 + (
                   SELECT count(*) FROM request_history
                   WHERE request_id = print_request.id AND kind = 'status_changed'
                     AND from_value = 'failed' AND to_value IN ('queued', 'waiting_on_filament')
               ) AS attempt
               FROM print_request
           )
           SELECT link.print_job_id, request.id AS "id!", title,
                  status AS "status: Status", job_count, username, priority,
                  count(current.id) AS "jobs!: i64",
                  count(*) FILTER (WHERE current_job.result = 'finished') AS "finished!: i64",
                  count(*) FILTER (WHERE current_job.result = 'failed') AS "failed!: i64"
           FROM request_print_job AS link
           JOIN requests AS request ON request.id = link.request_id
           JOIN user ON user.id = request.requester_id
           LEFT JOIN request_print_job AS current
                ON current.request_id = request.id AND current.attempt = request.attempt
           LEFT JOIN print_job AS current_job ON current_job.id = current.print_job_id
           WHERE link.print_job_id IN (SELECT value FROM json_each(?))
           GROUP BY link.id"#,
        jobs
    )
    .fetch_all(database)
    .await?;
    let requests = rows.into_iter().map(|row| {
        let progress = (row.jobs > 0).then_some(Progress {
            finished: row.finished,
            failed: row.failed,
            job_count: row.job_count,
        });
        let request = JobRequest {
            id: row.id,
            title: row.title,
            status: row.status,
            progress,
            requester: row.username,
            priority: row.priority,
        };
        (row.print_job_id, request)
    });
    Ok(requests.collect())
}

/// The request marked next to print on each of these printers, by printer. A printer where none
/// is marked isn't there.
pub async fn next_to_print_on(
    database: &mut SqliteConnection,
    printers: &[i64],
) -> Result<HashMap<i64, JobRequest>, Failure> {
    let printers = json!(printers).to_string();
    let rows = sqlx::query!(
        r#"WITH requests AS (
               SELECT print_request.*, 1 + (
                   SELECT count(*) FROM request_history
                   WHERE request_id = print_request.id AND kind = 'status_changed'
                     AND from_value = 'failed' AND to_value IN ('queued', 'waiting_on_filament')
               ) AS attempt
               FROM print_request
           )
           SELECT mark.printer_id, request.id AS "id!", title,
                  status AS "status: Status", job_count, username, priority,
                  count(current.id) AS "jobs!: i64",
                  count(*) FILTER (WHERE current_job.result = 'finished') AS "finished!: i64",
                  count(*) FILTER (WHERE current_job.result = 'failed') AS "failed!: i64"
           FROM next_to_print AS mark
           JOIN requests AS request ON request.id = mark.request_id
           JOIN user ON user.id = request.requester_id
           LEFT JOIN request_print_job AS current
                ON current.request_id = request.id AND current.attempt = request.attempt
           LEFT JOIN print_job AS current_job ON current_job.id = current.print_job_id
           WHERE mark.printer_id IN (SELECT value FROM json_each(?))
           GROUP BY mark.id"#,
        printers
    )
    .fetch_all(database)
    .await?;
    let requests = rows.into_iter().map(|row| {
        let progress = (row.jobs > 0).then_some(Progress {
            finished: row.finished,
            failed: row.failed,
            job_count: row.job_count,
        });
        let request = JobRequest {
            id: row.id,
            title: row.title,
            status: row.status,
            progress,
            requester: row.username,
            priority: row.priority,
        };
        (row.printer_id, request)
    });
    Ok(requests.collect())
}

/// The collection that a print job was put in directly.
#[derive(Serialize)]
pub struct JobCollection {
    id: i64,
    name: String,
    /// Whose use the job is. None once their account is deleted.
    owner: Option<String>,
}

/// The collection of each of these jobs, by job. A job in none isn't there.
pub async fn collections_of_jobs(
    database: &mut SqliteConnection,
    jobs: &[i64],
) -> Result<HashMap<i64, JobCollection>, Failure> {
    let jobs = json!(jobs).to_string();
    let rows = sqlx::query!(
        r#"SELECT print_job_id, collection.id AS "id!", name, username AS "owner?"
           FROM collection_print_job AS link
           JOIN collection ON collection.id = link.collection_id
           LEFT JOIN user ON user.id = collection.owner_id
           WHERE print_job_id IN (SELECT value FROM json_each(?))"#,
        jobs
    )
    .fetch_all(database)
    .await?;
    let collections = rows.into_iter().map(|row| {
        let collection = JobCollection {
            id: row.id,
            name: row.name,
            owner: row.owner,
        };
        (row.print_job_id, collection)
    });
    Ok(collections.collect())
}
