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
use super::active::{Choice, active, choices, wanted};
use super::needs::short_by_choice;
use super::pipeline::move_on;
use super::status::Status;
use crate::answers::Failure;
use crate::holds;
use crate::times::Time;

pub async fn stock_changed(database: &mut SqliteConnection, now: Time) -> Result<(), Failure> {
    react(database, now, None).await
}

/// The same, after somebody changed what this request holds. It takes no more by itself, or that
/// change would be undone at once.
pub async fn holds_changed_by_hand(
    database: &mut SqliteConnection,
    request: i64,
    now: Time,
) -> Result<(), Failure> {
    react(database, now, Some(request)).await
}

/// Queue a request that waits for filament if it holds all it needs now, without taking more.
pub async fn check(
    database: &mut SqliteConnection,
    request: i64,
    now: Time,
) -> Result<(), Failure> {
    let requests = active(database, None).await?;
    let Some(request) = requests.iter().find(|it| it.id == request) else {
        return Ok(());
    };
    if request.status == Status::Queued {
        return Ok(());
    }
    let choices = choices(database, None).await?;
    let short = short_by_choice(database).await?;
    let mut own = choices.iter().filter(|choice| choice.request == request.id);
    if own.all(|choice| choice.grams.is_some() && short.get(&choice.id) == Some(&0)) {
        move_on(
            database,
            request.id,
            request.status,
            Status::Queued,
            now,
            None,
        )
        .await?;
    }
    Ok(())
}

async fn react(
    database: &mut SqliteConnection,
    now: Time,
    only_checked: Option<i64>,
) -> Result<(), Failure> {
    let requests = active(database, None).await?;
    if requests.is_empty() {
        return Ok(());
    }
    let choices = choices(database, None).await?;
    let wanted = wanted(&requests, &choices);
    for request in &requests {
        if only_checked == Some(request.id) {
            check(database, request.id, now).await?;
            continue;
        }
        let own = || choices.iter().filter(|choice| choice.request == request.id);
        let is_queued = request.status == Status::Queued;
        if is_queued && !request.has_print_job {
            continue;
        }
        if !is_queued && own().any(|choice| choice.grams.is_none()) {
            continue;
        }
        let own: Vec<&Choice> = own().collect();
        let covered = hold_all(database, &own, &wanted, now).await?;
        let to = match (is_queued, covered) {
            (false, true) => Status::Queued,
            (true, false) => Status::WaitingOnFilament,
            _ => continue,
        };
        move_on(database, request.id, request.status, to, now, None).await?;
    }
    Ok(())
}

/// Where a request goes that has no print job running: it is queued if it holds all it still needs,
/// or can hold it now.
pub async fn between_jobs(
    database: &mut SqliteConnection,
    request: i64,
    now: Time,
) -> Result<Status, Failure> {
    let requests = active(database, Some(request)).await?;
    let choices = choices(database, Some(request)).await?;
    let own = choices.iter().filter(|choice| choice.request == request);
    let own: Vec<&Choice> = own.collect();
    let wanted = wanted(&requests, &choices);
    let covered = hold_all(database, &own, &wanted, now).await?;
    Ok(if covered {
        Status::Queued
    } else {
        Status::WaitingOnFilament
    })
}

/// Hold what these filaments of one request are short of. Whether they have all they need then.
async fn hold_all(
    database: &mut SqliteConnection,
    own: &[&Choice],
    wanted: &[(i64, i64)],
    now: Time,
) -> Result<bool, Failure> {
    let short = holds::short(database, FILAMENT_CHOICE, wanted).await?;
    let mut covered = true;
    for choice in own {
        covered &= hold_more(database, choice, &short, now).await?;
    }
    Ok(covered)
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
