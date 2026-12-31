//! What Editors and Admins set for a request's printing: which printer it is next to print on,
//! and how many print jobs it takes.
//!
//! The next print job that starts on a marked printer is the request's. When as many of its jobs
//! have finished as the job count says, the request is Done. The Python server does that, when it
//! hears from the printer (`print_requests/printing.py`).
//!
//! Each finished job uses up a share of what is held: the grams of each hold, over the jobs that
//! are still to print. The shares are set again with the job count.

use axum::extract::State;
use axum::http::Uri;

use super::FILAMENT_CHOICE;
use super::detail::{Answer, answer, is_markable};
use super::gates::{RunsPrinting, forbidden};
use super::history::{self, Entry, Kind, Who};
use super::notices::{self, Moved};
use super::pipeline::{Move, check_seen, move_to_done};
use super::print_jobs::progress;
use super::request::{PrintRequest, touch};
use super::status::Status;
use crate::answers::Failure;
use crate::app::App;
use crate::catalog::CatalogSettings;
use crate::fields::{Mistake, choice};
use crate::json::Json;
use crate::query::number_before_last;
use crate::sent::Sent;
use crate::stock::Change;
use crate::values::{number, number_between};

/// `POST /api/v1/requests/{id}/next-to-print`
pub async fn mark_next_to_print(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: RunsPrinting(caller),
        mut fields,
    }: Sent<RunsPrinting>,
) -> Answer {
    let id = fields.of_path(number_before_last("request_id", &uri));
    let seen = fields.required("from_status", choice);
    let printer = fields.required("printer_id", number);
    let job_count = fields.optional("job_count", job_count);
    let (id, seen, printer) = fields.finish(|| Some((id?, seen?, printer?)))?;
    let job_count = job_count.unwrap_or(1);

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let now = change.now;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    check_seen(&request, seen)?;
    let progress = progress(&mut change, &request).await?;
    if !is_markable(request.status, progress.as_ref()) {
        return Err(forbidden(
            "Only a Queued request, or one waiting on filament after a print job, can be marked \
             next to print.",
        ));
    }
    let name = sqlx::query_scalar!("SELECT name FROM printer WHERE id = ?", printer)
        .fetch_optional(&mut *change)
        .await?;
    let Some(name) = name else {
        return Err(Failure::InForm(vec![("printer_id", "Choose a printer.")]));
    };
    check_range(job_count)?;
    let finished = progress.map_or(0, |progress| progress.finished);
    if job_count <= finished {
        let why = format!("Give more than the {finished} already printed.");
        return Err(Failure::InField("job_count", why));
    }

    let who = Who::of(&caller);
    let marked = sqlx::query_scalar!(
        "SELECT request_id FROM next_to_print WHERE printer_id = ?",
        printer
    )
    .fetch_optional(&mut *change)
    .await?;
    if marked != Some(id) {
        let entry = || Entry {
            to: Some(name.clone()),
            ..Entry::default()
        };
        if let Some(other) = marked {
            sqlx::query!("DELETE FROM next_to_print WHERE printer_id = ?", printer)
                .execute(&mut *change)
                .await?;
            history::add(&mut change, other, Kind::Unmarked, who, now, entry()).await?;
            touch(&mut change, other, now).await?;
        }
        let at = now.stored();
        sqlx::query!(
            "INSERT INTO next_to_print (printer_id, request_id, printer_name, marked_at)
             VALUES (?, ?, ?, ?)",
            printer,
            id,
            name,
            at
        )
        .execute(&mut *change)
        .await?;
        history::add(&mut change, id, Kind::NextToPrint, who, now, entry()).await?;
        touch(&mut change, id, now).await?;
    }
    store_count(&mut change, &request, job_count, who).await?;
    set_shares(&mut change, id, job_count - finished).await?;
    answer(change.finish().await?, &app, settings, &caller, id).await
}

/// `PUT /api/v1/requests/{id}/job-count`. If as many jobs have finished already, the request is
/// Done.
pub async fn set_job_count(
    State(app): State<App>,
    uri: Uri,
    Sent {
        caller: RunsPrinting(caller),
        mut fields,
    }: Sent<RunsPrinting>,
) -> Answer {
    let id = fields.of_path(number_before_last("request_id", &uri));
    let seen = fields.required("from_status", choice);
    let count = fields.required("job_count", job_count);
    let (id, seen, count) = fields.finish(|| Some((id?, seen?, count?)))?;

    let settings = CatalogSettings::read(&app).await?;
    let mut change = Change::start(&app).await?;
    let request = PrintRequest::find(&mut change, &caller, id).await?;
    check_seen(&request, seen)?;
    if !matches!(
        request.status,
        Status::WaitingOnFilament | Status::Queued | Status::Printing
    ) {
        let why = "The job count can be changed only while a request is being printed.";
        return Err(forbidden(why));
    }
    check_range(count)?;
    let progress = progress(&mut change, &request).await?;
    let finished = progress.map_or(0, |progress| progress.finished);
    let is_done = count <= finished;
    store_count(&mut change, &request, count.max(finished), Who::of(&caller)).await?;
    if is_done {
        move_to_done(&mut change, &request).await?;
    } else {
        set_shares(&mut change, id, count - finished).await?;
    }

    let shown = answer(change.finish().await?, &app, settings, &caller, id).await?;
    if is_done {
        let moved = Moved {
            the_move: Move {
                to: Status::Done,
                reason_required: false,
                photos: false,
                tells: true,
            },
            then: None,
            note: String::new(),
            // The server moved it, so also a requester who changed the count is told.
            by: None,
            photos: Vec::new(),
        };
        notices::moved(&app, &request, &moved).await;
    }
    Ok(shown)
}

/// A number of any size that could be meant. Which are allowed is told beside the field.
fn job_count(value: Json) -> Result<i64, Mistake> {
    number_between(i64::MIN, 10_000)(value)
}

fn check_range(job_count: i64) -> Result<(), Failure> {
    if (1..=1000).contains(&job_count) {
        Ok(())
    } else {
        let why = "The job count must be 1 to 1,000.";
        Err(Failure::InForm(vec![("job_count", why)]))
    }
}

async fn store_count(
    change: &mut Change,
    request: &PrintRequest,
    job_count: i64,
    who: Who,
) -> Result<(), Failure> {
    if job_count == request.job_count {
        return Ok(());
    }
    let now = change.now;
    let entry = Entry {
        from: Some(request.job_count.to_string()),
        to: Some(job_count.to_string()),
        ..Entry::default()
    };
    history::add(change, request.id, Kind::JobCountChanged, who, now, entry).await?;
    sqlx::query!(
        "UPDATE print_request SET job_count = ? WHERE id = ?",
        job_count,
        request.id
    )
    .execute(&mut **change)
    .await?;
    touch(change, request.id, now).await
}

/// Set what each job that is still to print will take of each hold, rounded up.
async fn set_shares(change: &mut Change, request: i64, jobs_left: i64) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO hold_share (hold_id, grams)
         SELECT spool_hold.id, (spool_hold.grams + ?1 - 1) / ?1
         FROM spool_hold JOIN filament_choice AS choice ON choice.id = holder_id
         WHERE holder_type = ?2 AND request_id = ?3 AND released_at IS NULL
         ON CONFLICT (hold_id) DO UPDATE SET grams = excluded.grams",
        jobs_left,
        FILAMENT_CHOICE,
        request
    )
    .execute(&mut **change)
    .await?;
    Ok(())
}
