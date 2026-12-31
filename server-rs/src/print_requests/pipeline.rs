//! The moves a request makes from one status to another, and who makes each of them.
//!
//! Every move is one entry in the history. The server makes some by itself (`move_on`): those are
//! never offered to anyone, so they aren't in `PIPELINE`.

use axum::http::StatusCode;
use serde::Serialize;
use sqlx::SqliteConnection;

use super::FILAMENT_CHOICE;
use super::gates::forbidden;
use super::history::{self, Entry, Kind, Who};
use super::request::PrintRequest;
use super::status::Status;
use crate::answers::Failure;
use crate::holds;
use crate::spaces::without_spaces;
use crate::stock::Change;
use crate::times::Time;

const LONGEST_NOTE: usize = 500;

/// As whom somebody moves a request. An Admin is `staff` too, unless it is ADMIN_TOKEN.
#[derive(Clone, Copy)]
pub struct Movers {
    pub admin: bool,
    /// They run the printing.
    pub staff: bool,
    pub requester: bool,
}

enum By {
    Admin,
    /// Editors and Admins.
    Staff,
    /// They, or the requester.
    Anyone,
    Requester,
}

enum Reason {
    /// There may be a note.
    Optional,
    Needed,
    /// Needed, but not from someone whose own request it is.
    NeededByOthers,
}

struct Rule {
    from: &'static [Status],
    to: Status,
    by: By,
    reason: Reason,
    /// Whether the requester is told.
    tells: bool,
}

const fn rule(from: &'static [Status], to: Status, by: By, reason: Reason, tells: bool) -> Rule {
    Rule {
        from,
        to,
        by,
        reason,
        tells,
    }
}

use Status::{
    Approved, Cancelled, Done, Failed, PickedUp, Printing, Queued, Rejected, Submitted,
    WaitingOnFilament,
};

const BEFORE_PRINTING: &[Status] = &[Submitted, Approved, WaitingOnFilament, Queued];

/// In the order in which they are offered. The first one that somebody may make counts, so what
/// an Admin does to their own request, they do as the Admin.
const PIPELINE: [Rule; 13] = [
    rule(&[Submitted], Approved, By::Admin, Reason::Optional, true),
    rule(&[Submitted], Rejected, By::Admin, Reason::Needed, true),
    rule(&[Approved], Queued, By::Admin, Reason::Optional, false),
    rule(
        &[Approved],
        WaitingOnFilament,
        By::Admin,
        Reason::Optional,
        true,
    ),
    rule(
        &[WaitingOnFilament],
        Queued,
        By::Admin,
        Reason::Optional,
        false,
    ),
    rule(&[Queued], Printing, By::Staff, Reason::Optional, true),
    rule(&[Printing], Done, By::Staff, Reason::Optional, true),
    rule(&[Printing], Failed, By::Staff, Reason::Optional, true),
    // To print it again. Without enough filament it goes to Waiting on Filament instead.
    rule(&[Failed], Queued, By::Staff, Reason::Optional, false),
    rule(
        &[Status::Done],
        PickedUp,
        By::Anyone,
        Reason::Optional,
        false,
    ),
    rule(
        BEFORE_PRINTING,
        Cancelled,
        By::Admin,
        Reason::NeededByOthers,
        true,
    ),
    rule(
        BEFORE_PRINTING,
        Cancelled,
        By::Requester,
        Reason::Optional,
        false,
    ),
    rule(
        &[Failed],
        Cancelled,
        By::Staff,
        Reason::NeededByOthers,
        true,
    ),
];

/// A move that somebody may make now.
#[derive(Clone, Copy, Serialize)]
pub struct Move {
    #[serde(rename = "to_status")]
    pub to: Status,
    pub reason_required: bool,
    /// Whether photos can be saved with it.
    pub photos: bool,
    #[serde(skip)]
    pub tells: bool,
}

/// The moves from this status, one for each status they go to.
pub fn offered(status: Status, movers: Movers) -> Vec<Move> {
    let mut found: Vec<Move> = Vec::new();
    for rule in PIPELINE.iter().filter(|it| it.from.contains(&status)) {
        let staff = movers.admin || movers.staff;
        let may = match rule.by {
            By::Admin => movers.admin,
            By::Staff => staff,
            By::Anyone => staff || movers.requester,
            By::Requester => movers.requester,
        };
        if !may || found.iter().any(|it| it.to == rule.to) {
            continue;
        }
        found.push(Move {
            to: rule.to,
            reason_required: match rule.reason {
                Reason::Optional => false,
                Reason::Needed => true,
                Reason::NeededByOthers => !movers.requester,
            },
            photos: rule.to == Done,
            tells: rule.tells,
        });
    }
    found
}

/// The move that somebody asks for, and the note with it. `seen` is the status they saw the
/// request in: if it has another by now, they decided on something that is no longer so.
pub fn check(
    request: &PrintRequest,
    seen: Status,
    to: Status,
    movers: Movers,
    note: &str,
) -> Result<(Move, String), Failure> {
    check_seen(request, seen)?;
    let offered = offered(request.status, movers);
    let Some(found) = offered.into_iter().find(|it| it.to == to) else {
        return Err(forbidden("You can't move this request to that status."));
    };
    let note = without_spaces(note);
    if note.chars().count() > LONGEST_NOTE {
        return Err(Failure::InForm(vec![(
            "note",
            "Keep it to 500 characters.",
        )]));
    }
    if found.reason_required && note.is_empty() {
        return Err(Failure::InForm(vec![("note", "Give a reason.")]));
    }
    Ok((found, note.to_owned()))
}

pub fn check_seen(request: &PrintRequest, seen: Status) -> Result<(), Failure> {
    if request.status == seen {
        Ok(())
    } else {
        Err(changed())
    }
}

/// The answer to somebody who decided on something that is no longer so.
pub fn changed() -> Failure {
    let why = "This request has changed. Reload to see it.";
    Failure::Refused(StatusCode::CONFLICT, why)
}

/// Make a move that was checked.
pub async fn record(
    change: &mut Change,
    request: &PrintRequest,
    to: Status,
    who: Who,
    note: &str,
) -> Result<(), Failure> {
    let entry = Entry {
        note: (!note.is_empty()).then(|| note.to_owned()),
        ..between(request.status, to)
    };
    let now = change.now;
    history::add(change, request.id, Kind::StatusChanged, who, now, entry).await?;
    set_status(change, request.id, to, now).await?;
    end(change, request.id, to).await
}

/// Move a request to Done, because its print jobs are. `printer` is as in `move_on`.
pub async fn move_to_done(
    change: &mut Change,
    request: &PrintRequest,
    printer: Option<&str>,
) -> Result<(), Failure> {
    let now = change.now;
    move_on(change, request.id, request.status, Done, now, printer).await?;
    end(change, request.id, Done).await
}

/// Move a request without anyone asking for it, to a status in which it isn't over. `printer` is
/// the name of the one whose print job is the reason, if a printer reported that.
pub async fn move_on(
    database: &mut SqliteConnection,
    request: i64,
    from: Status,
    to: Status,
    now: Time,
    printer: Option<&str>,
) -> Result<(), Failure> {
    let entry = Entry {
        automatic: true,
        printer: printer.map(str::to_owned),
        ..between(from, to)
    };
    let who = Who::default();
    history::add(database, request, Kind::StatusChanged, who, now, entry).await?;
    set_status(database, request, to, now).await
}

fn between(from: Status, to: Status) -> Entry {
    Entry {
        from: Some(from.name().to_owned()),
        to: Some(to.name().to_owned()),
        ..Entry::default()
    }
}

async fn set_status(
    database: &mut SqliteConnection,
    request: i64,
    status: Status,
    now: Time,
) -> Result<(), Failure> {
    let now = now.stored();
    sqlx::query!(
        "UPDATE print_request SET status = ?, updated_at = ? WHERE id = ?",
        status,
        now,
        request
    )
    .execute(database)
    .await?;
    Ok(())
}

/// A request that is Done, Failed or Cancelled gets no more print jobs: it is next to print
/// nowhere, and lets go of its filament.
async fn end(change: &mut Change, request: i64, status: Status) -> Result<(), Failure> {
    let reason = match status {
        Done => "done",
        Failed => "failed",
        Cancelled => "cancelled",
        _ => return Ok(()),
    };
    sqlx::query!("DELETE FROM next_to_print WHERE request_id = ?", request)
        .execute(&mut **change)
        .await?;
    let choices = sqlx::query_scalar!(
        "SELECT id FROM filament_choice WHERE request_id = ? ORDER BY position",
        request
    )
    .fetch_all(&mut **change)
    .await?;
    for choice in choices {
        if holds::release(change, FILAMENT_CHOICE, choice, reason).await? {
            change.stock_changed();
        }
    }
    Ok(())
}
