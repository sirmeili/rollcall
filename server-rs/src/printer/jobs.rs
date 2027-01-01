//! The print jobs that a printer runs, as its reports tell of them.
//!
//! - A job is kept from the first report that it runs (preparing, printing or paused) with a task
//!   ID, and ends with the first report that it finished or failed.
//! - Another task ID is another job. The printer says that a job finished until the next one
//!   starts, so one that ended while nobody listened ends when the printer is heard again, at that
//!   time. A job that was only ever heard to have ended isn't one that RollCall saw run, and isn't
//!   kept.
//! - A job that another replaces without an end ended unseen.
//! - Each AMS slot that `tray_now` points at while the job runs is one of its slots, with the
//!   spool in it then. Pausing changes nothing here: it is only what the printer does now.
//! - What the job used of each of those spools is worked out when it ends (`print_jobs/used.rs`),
//!   with the progress that it reported last while it ran.
//!
//! The job that runs is read from the database, so after a restart it is still the same.

use super::job::{Job, State};
use crate::answers::Failure;
use crate::print_jobs::{JobResult, measure, start_percent};
use crate::stock::Change;

/// A job that has started and not ended.
struct Running {
    id: i64,
    task_id: String,
}

/// Bring the printer's jobs up to date with its job as last reported. The jobs that started or
/// ended, in that order.
pub async fn track(
    change: &mut Change,
    printer: i64,
    name: &str,
    job: &Job,
) -> Result<Vec<i64>, Failure> {
    let mut changed = Vec::new();
    let mut running = running(change, printer).await?;
    let replaced = job.task_id.is_some() && (job.runs() || job.has_ended());
    if let Some(old) = &running
        && replaced
        && job.task_id.as_deref() != Some(&old.task_id)
    {
        end(change, printer, old.id, JobResult::EndNotSeen, None).await?;
        changed.push(old.id);
        running = None;
    }
    if job.runs()
        && let Some(task_id) = &job.task_id
    {
        let id = match running {
            Some(running) => running.id,
            None => {
                let now = change.now.stored();
                let id = sqlx::query_scalar!(
                    r#"INSERT INTO print_job (printer_id, printer_name, task_id, started_at)
                       VALUES (?, ?, ?, ?) RETURNING id AS "id!""#,
                    printer,
                    name,
                    task_id,
                    now
                )
                .fetch_one(&mut **change)
                .await?;
                changed.push(id);
                id
            }
        };
        if let Some(job_name) = &job.name {
            sqlx::query!(
                "UPDATE print_job SET name = ?1 WHERE id = ?2 AND name IS NOT ?1",
                job_name,
                id
            )
            .execute(&mut **change)
            .await?;
        }
        if let Some(slot) = job.slot {
            let used = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT * FROM print_job_slot
                                  WHERE print_job_id = ? AND ams_index = ? AND tray_index = ?)
                       AS "used!: bool""#,
                id,
                slot.unit,
                slot.tray
            )
            .fetch_one(&mut **change)
            .await?;
            if !used {
                let (spool, percent) = start_percent(change, printer, slot.unit, slot.tray).await?;
                sqlx::query!(
                    "INSERT INTO print_job_slot (print_job_id, ams_index, tray_index, spool_id,
                                                 start_pct)
                     VALUES (?, ?, ?, ?, ?)",
                    id,
                    slot.unit,
                    slot.tray,
                    spool,
                    percent
                )
                .execute(&mut **change)
                .await?;
            }
        }
    } else if let Some(running) = running
        && let Some(state) = job.state.filter(|state| state.has_ended())
    {
        let result = if state == State::Finished {
            JobResult::Finished
        } else {
            JobResult::Failed
        };
        end(change, printer, running.id, result, job.progress).await?;
        changed.push(running.id);
    }
    Ok(changed)
}

async fn running(change: &mut Change, printer: i64) -> Result<Option<Running>, Failure> {
    let found = sqlx::query_as!(
        Running,
        r#"SELECT id AS "id!", task_id FROM print_job
           WHERE printer_id = ? AND ended_at IS NULL
           ORDER BY started_at DESC, id DESC LIMIT 1"#,
        printer
    )
    .fetch_optional(&mut **change)
    .await?;
    Ok(found)
}

async fn end(
    change: &mut Change,
    printer: i64,
    job: i64,
    result: JobResult,
    progress: Option<i64>,
) -> Result<(), Failure> {
    let now = change.now.stored();
    sqlx::query!(
        "UPDATE print_job SET ended_at = ?, result = ?, progress_pct = ? WHERE id = ?",
        now,
        result,
        progress,
        job
    )
    .execute(&mut **change)
    .await?;
    measure(change, job, printer).await
}

/// The print job that a job the printer tells of is: the printer's latest with its task. None
/// before it is kept.
pub async fn recorded(
    database: &mut sqlx::SqliteConnection,
    printer: i64,
    job: Option<&Job>,
) -> Result<Option<i64>, Failure> {
    let Some(task_id) = job.and_then(|job| job.task_id.as_deref()) else {
        return Ok(None);
    };
    let found = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM print_job WHERE printer_id = ? AND task_id = ?
           ORDER BY started_at DESC, id DESC LIMIT 1"#,
        printer,
        task_id
    )
    .fetch_optional(database)
    .await?;
    Ok(found)
}
