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
use super::active::{Choice, Request, active, choices, wanted};
use crate::answers::Failure;
use crate::holds;
use crate::times::Time;

const QUEUED: &str = "queued";
const WAITING: &str = "waiting_on_filament";

pub async fn stock_changed(database: &mut SqliteConnection, now: Time) -> Result<(), Failure> {
    let requests = active(database).await?;
    if requests.is_empty() {
        return Ok(());
    }
    let choices = choices(database).await?;
    let wanted = wanted(&requests, &choices);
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
    let Some(product) = choice.product(database).await? else {
        return Ok(false);
    };
    let kind = FILAMENT_CHOICE;
    let missing = holds::place(database, kind, choice.id, product, missing, now).await?;
    Ok(missing == 0)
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
