//! What print requests do when the stock changes (ADR-0020). It is in the transaction of the
//! change, so nobody sees the one without the other.
//!
//! In the order of the list of active requests:
//!
//! - One that waits for filament holds what there is now. Once each of its filaments is covered,
//!   it is queued.
//! - One that is queued between two of its print jobs may have lost some of what it held. It holds
//!   more, or else waits for filament.
//!
//! These moves are automatic, and nobody is told about them.
//!
//! The Python server has the same in `print_requests/filament_retry.py`, for the changes that its
//! routes and the printers make. A change to one is made in both.

use std::collections::HashMap;

use sqlx::SqliteConnection;

use super::FILAMENT_CHOICE;
use crate::answers::Failure;
use crate::holds;
use crate::products::links;
use crate::times::Time;

const QUEUED: &str = "queued";
const WAITING: &str = "waiting_on_filament";

/// A request that holds filament but isn't printing.
struct Request {
    id: i64,
    status: String,
    /// It has a print job since it was last sent back to be printed anew.
    has_print_job: bool,
}

/// One of the filaments of a request.
struct Choice {
    id: i64,
    request: i64,
    product: Option<i64>,
    /// Or a catalog color, held on whichever product is linked to it.
    color: Option<String>,
    /// None: it was approved before grams were asked for.
    grams: Option<i64>,
    /// What its finished print jobs already used of that.
    used: i64,
}

pub async fn stock_changed(database: &mut SqliteConnection, now: Time) -> Result<(), Failure> {
    let requests = active(database).await?;
    if requests.is_empty() {
        return Ok(());
    }
    let choices = choices(database).await?;
    // What each filament still needs, in the order in which they are served.
    let mut wanted = Vec::new();
    for request in &requests {
        let mut own: Vec<&Choice> = choices.iter().filter(|c| c.request == request.id).collect();
        own.sort_by_key(|choice| choice.id);
        for choice in own {
            if let Some(grams) = choice.grams {
                wanted.push((choice.id, (grams - choice.used).max(0)));
            }
        }
    }
    for request in &requests {
        let own = || choices.iter().filter(|choice| choice.request == request.id);
        let is_queued = request.status == QUEUED;
        if is_queued && !request.has_print_job {
            continue;
        }
        if !is_queued && own().any(|choice| choice.grams.is_none()) {
            continue;
        }
        let short = holds::short(database, FILAMENT_CHOICE, &wanted).await?;
        let mut covered = true;
        for choice in own() {
            covered &= hold_more(database, choice, &short, now).await?;
        }
        match (is_queued, covered) {
            (false, true) => move_to(database, request, QUEUED, now).await?,
            (true, false) => move_to(database, request, WAITING, now).await?,
            _ => {}
        }
    }
    Ok(())
}

/// Hold what a filament is short of. Whether it has all it needs then.
async fn hold_more(
    database: &mut SqliteConnection,
    choice: &Choice,
    short: &HashMap<i64, i64>,
    now: Time,
) -> Result<bool, Failure> {
    let missing = short.get(&choice.id).copied().unwrap_or(0);
    if missing == 0 {
        return Ok(true);
    }
    let product = match (choice.product, &choice.color) {
        (Some(product), _) => Some(product),
        (None, Some(color)) => links::product_of(database, color).await?,
        (None, None) => None,
    };
    let Some(product) = product else {
        return Ok(false);
    };
    let kind = FILAMENT_CHOICE;
    let missing = holds::place(database, kind, choice.id, product, missing, now).await?;
    Ok(missing == 0)
}

/// The requests that hold filament or wait for it, in the order in which they are listed.
async fn active(database: &mut SqliteConnection) -> Result<Vec<Request>, Failure> {
    let requests = sqlx::query_as!(
        Request,
        r#"SELECT id AS "id!", status, EXISTS (
               SELECT 1 FROM request_print_job AS job
               WHERE job.request_id = print_request.id AND job.attempt = 1 + (
                   SELECT count(*) FROM request_history AS history
                   WHERE history.request_id = print_request.id
                     AND kind = 'status_changed' AND from_value = 'failed'
                     AND to_value IN ('queued', 'waiting_on_filament')
               )
           ) AS "has_print_job!: bool"
           FROM print_request
           WHERE status IN ('approved', 'waiting_on_filament', 'queued')
           ORDER BY CASE priority WHEN 'urgent' THEN 0 WHEN 'normal' THEN 1 ELSE 2 END,
                    needed_by IS NULL, needed_by, created_at, id"#
    )
    .fetch_all(database)
    .await?;
    Ok(requests)
}

/// All of these requests' filaments, in the order in which they were chosen.
async fn choices(database: &mut SqliteConnection) -> Result<Vec<Choice>, Failure> {
    let choices = sqlx::query_as!(
        Choice,
        r#"SELECT choice.id AS "id!", choice.request_id AS request, product_id AS product,
                  catalog_uuid AS color, choice.grams, coalesce((
                      SELECT sum(taken_share.grams)
                      FROM taken_share
                      JOIN spool_hold ON spool_hold.id = taken_share.hold_id
                      JOIN request_print_job AS job ON job.id = taken_share.request_print_job_id
                      WHERE spool_hold.holder_type = ? AND spool_hold.holder_id = choice.id
                        AND job.attempt = 1 + (
                            SELECT count(*) FROM request_history AS history
                            WHERE history.request_id = job.request_id
                              AND kind = 'status_changed' AND from_value = 'failed'
                              AND to_value IN ('queued', 'waiting_on_filament')
                        )
                  ), 0) AS "used!: i64"
           FROM filament_choice AS choice JOIN print_request ON print_request.id = request_id
           WHERE status IN ('approved', 'waiting_on_filament', 'queued')
           ORDER BY choice.request_id, choice.position, choice.id"#,
        FILAMENT_CHOICE
    )
    .fetch_all(database)
    .await?;
    Ok(choices)
}

/// An automatic move, which the request's history shows.
async fn move_to(
    database: &mut SqliteConnection,
    request: &Request,
    status: &str,
    now: Time,
) -> Result<(), Failure> {
    let now = now.stored();
    sqlx::query!(
        "INSERT INTO request_history (request_id, kind, at, from_value, to_value, automatic)
         VALUES (?, 'status_changed', ?, ?, ?, TRUE)",
        request.id,
        now,
        request.status,
        status
    )
    .execute(&mut *database)
    .await?;
    sqlx::query!(
        "UPDATE print_request SET status = ?, updated_at = ? WHERE id = ?",
        status,
        now,
        request.id
    )
    .execute(database)
    .await?;
    Ok(())
}
