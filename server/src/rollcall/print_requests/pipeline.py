"""The request pipeline: every move a print request may make between request statuses, who
may make it, whether it needs a reason, whether it takes photos, and whether it emails the
requester.

This is the only place that changes a request's status. The API, the detail page's buttons
and later automatic moves (from filament holds, #77, and the printer, #80) all go through
`allowed_moves` and `make_move`; a new move is a new row in `PIPELINE`, and an automatic one
is made by a new kind of mover with no user.

A move names the status it expects the request to be in, so a move made on a stale page is
refused rather than made twice. Each move writes one `status_changed` history entry with the
from and to status, the user, the time and the note or reason.
"""

from dataclasses import dataclass, replace
from datetime import datetime
from enum import StrEnum

from rollcall.db.models import MachineToken, User
from rollcall.db.request_models import PrintRequest, RequestHistory
from rollcall.domain.enums import HistoryKind, RequestStatus
from rollcall.print_requests.refused import Refused

NOTE_MAX = 500
NOTE = "note"

STALE = "This request has changed. Reload to see it."
NOT_YOURS_TO_MOVE = "You can't move this request to that status."
REASON_NEEDED = "Give a reason."
NOTE_TOO_LONG = f"Keep it to {NOTE_MAX} characters."


class Mover(StrEnum):
    """Who makes a move."""

    ADMIN = "admin"
    # A signed-in Editor, or Admin, who runs the printing stage: every move from Queued on.
    EDITOR = "editor"
    # The request's own requester, whether or not they still hold Requester (ADR-0017).
    REQUESTER = "requester"
    # RollCall itself, with no user, such as the move on after Approve. Never one of a
    # caller's movers, so its moves are never offered to anyone.
    AUTOMATIC = "automatic"


class Note(StrEnum):
    """What a move asks for alongside it."""

    # A note, which may be left empty.
    OPTIONAL = "optional"
    # A reason, which may not be empty.
    REASON = "reason"


@dataclass(frozen=True)
class Move:
    from_status: RequestStatus
    to_status: RequestStatus
    by: Mover
    note: Note
    emails_requester: bool
    # What an Admin moving their own request is asked for instead.
    owner_note: Note | None = None
    # Up to 4 photos of the finished print may be saved with it.
    photos: bool = False
    # Offered to callers. A move that isn't is made only as the landing of one that is.
    offered: bool = True

    @property
    def needs_reason(self) -> bool:
        return self.note is Note.REASON


S = RequestStatus


def _printing(move: Move) -> tuple[Move, Move]:
    """An Admin's move in the printing stage, and the same move by an Editor, who runs it."""
    return move, replace(move, by=Mover.EDITOR)


# In the order the detail page offers them, the main next step first.
PIPELINE: tuple[Move, ...] = (
    Move(S.SUBMITTED, S.APPROVED, Mover.ADMIN, Note.OPTIONAL, emails_requester=True),
    Move(S.SUBMITTED, S.REJECTED, Mover.ADMIN, Note.REASON, emails_requester=True),
    Move(S.APPROVED, S.QUEUED, Mover.ADMIN, Note.OPTIONAL, emails_requester=False),
    Move(S.APPROVED, S.WAITING_ON_FILAMENT, Mover.ADMIN, Note.OPTIONAL, emails_requester=True),
    # On after Approve, by where its holds left it; the Approved email already says which.
    Move(S.APPROVED, S.QUEUED, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=False),
    Move(S.APPROVED, S.WAITING_ON_FILAMENT, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=False),
    Move(S.WAITING_ON_FILAMENT, S.QUEUED, Mover.ADMIN, Note.OPTIONAL, emails_requester=False),
    # Retried when stock changes, once its holds cover every choice.
    Move(S.WAITING_ON_FILAMENT, S.QUEUED, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=False),
    *_printing(Move(S.QUEUED, S.PRINTING, Mover.ADMIN, Note.OPTIONAL, emails_requester=True)),
    # The printer's moves (#353): a job of a request marked Next to print starts, and ends.
    # Only the first move to Printing in an attempt notifies (`printing_jobs`).
    Move(S.QUEUED, S.PRINTING, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=True),
    Move(S.WAITING_ON_FILAMENT, S.PRINTING, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=True),
    Move(S.PRINTING, S.QUEUED, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=False),
    # Between jobs, when the holds left can't cover the jobs still to print (#354).
    Move(S.PRINTING, S.WAITING_ON_FILAMENT, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=False),
    Move(S.QUEUED, S.WAITING_ON_FILAMENT, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=False),
    Move(S.PRINTING, S.DONE, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=True),
    # Done between jobs, after a person links a finished job, corrects one to finished or
    # lowers the job count (#355).
    Move(S.QUEUED, S.DONE, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=True),
    Move(S.WAITING_ON_FILAMENT, S.DONE, Mover.AUTOMATIC, Note.OPTIONAL, emails_requester=True),
    *_printing(
        Move(S.PRINTING, S.DONE, Mover.ADMIN, Note.OPTIONAL, emails_requester=True, photos=True)
    ),
    *_printing(Move(S.PRINTING, S.FAILED, Mover.ADMIN, Note.OPTIONAL, emails_requester=True)),
    # Reprint: another attempt of the same request. One move is offered; it lands on
    # Waiting on Filament instead when its holds don't cover every choice.
    *_printing(Move(S.FAILED, S.QUEUED, Mover.ADMIN, Note.OPTIONAL, emails_requester=False)),
    *_printing(
        Move(
            S.FAILED,
            S.WAITING_ON_FILAMENT,
            Mover.ADMIN,
            Note.OPTIONAL,
            emails_requester=False,
            offered=False,
        )
    ),
    *_printing(Move(S.DONE, S.PICKED_UP, Mover.ADMIN, Note.OPTIONAL, emails_requester=False)),
    Move(S.DONE, S.PICKED_UP, Mover.REQUESTER, Note.OPTIONAL, emails_requester=False),
    # Cancel, while the request hasn't started printing; last, so the next steps come first.
    *(
        Move(status, S.CANCELLED, Mover.REQUESTER, Note.OPTIONAL, emails_requester=False)
        for status in (S.SUBMITTED, S.APPROVED, S.WAITING_ON_FILAMENT, S.QUEUED)
    ),
    *(
        Move(
            status,
            S.CANCELLED,
            Mover.ADMIN,
            Note.REASON,
            emails_requester=True,
            owner_note=Note.OPTIONAL,
        )
        for status in (S.SUBMITTED, S.APPROVED, S.WAITING_ON_FILAMENT, S.QUEUED)
    ),
    *_printing(
        Move(
            S.FAILED,
            S.CANCELLED,
            Mover.ADMIN,
            Note.REASON,
            emails_requester=True,
            owner_note=Note.OPTIONAL,
        )
    ),
)


@dataclass(frozen=True)
class Moved:
    """A move that was made: which one, by whom (None for a token or an automatic move), its
    note or reason, trimmed ("" for none), and where an automatic move took the request
    straight after it, if anywhere."""

    request: PrintRequest
    move: Move
    user: User | None
    note: str = ""
    then: RequestStatus | None = None


# Where a request's filament choices are held, and may be short.
HOLDING = (S.APPROVED, S.WAITING_ON_FILAMENT, S.QUEUED)

# Reprint: the move offered out of Failed, to Queued. Its moves, wherever it lands.
REPRINT = (S.FAILED, S.QUEUED)
REPRINTS = {REPRINT, (S.FAILED, S.WAITING_ON_FILAMENT)}


def attempt(request: PrintRequest) -> int:
    """Which try at printing this is: 1, plus 1 for each Reprint in its history. There is no
    attempt table or field; a reprinted request stays the same request."""
    return 1 + sum(
        1
        for entry in request.history
        if entry.kind == HistoryKind.STATUS_CHANGED
        and (entry.from_value, entry.to_value) in REPRINTS
    )


def allowed_moves(request: PrintRequest, movers: set[Mover]) -> list[Move]:
    """The moves these movers may make from the request's status now, one per status they
    lead to. A mover who is both an Admin or Editor and the requester moves as the Admin or
    Editor, asked for the move's owner note where it has one; an Admin and Editor moves as
    the Admin."""
    found: dict[RequestStatus, Move] = {}
    for rule in PIPELINE:
        if rule.from_status != request.status or rule.by not in movers or not rule.offered:
            continue
        held = found.get(rule.to_status)
        if held is None or (held.by is Mover.REQUESTER and rule.by is not Mover.REQUESTER):
            found[rule.to_status] = rule
    if Mover.REQUESTER in movers:
        found = {to: _as_owner(rule) for to, rule in found.items()}
    return list(found.values())


def _as_owner(rule: Move) -> Move:
    if rule.owner_note is None:
        return rule
    return replace(rule, note=rule.owner_note)


def clean_note(note: str, rule: Move) -> str:
    """The note trimmed; refused INVALID if it is too long, or empty where a reason is needed."""
    cleaned = note.strip()
    if len(cleaned) > NOTE_MAX:
        raise Refused.invalid({NOTE: NOTE_TOO_LONG})
    if rule.needs_reason and not cleaned:
        raise Refused.invalid({NOTE: REASON_NEEDED})
    return cleaned


def check_move(
    request: PrintRequest,
    *,
    expected: RequestStatus,
    to_status: RequestStatus,
    movers: set[Mover],
    note: str,
) -> tuple[Move, str]:
    """The move the caller asks for and its trimmed note, or a refusal: STALE when the
    request has left `expected`, FORBIDDEN when the caller may not make this move, and
    INVALID for the note."""
    if request.status != expected:
        raise Refused.stale(STALE)
    rule = next((m for m in allowed_moves(request, movers) if m.to_status == to_status), None)
    if rule is None:
        raise Refused.forbidden(NOT_YOURS_TO_MOVE)
    return rule, clean_note(note, rule)


def landing(rule: Move, to_status: RequestStatus) -> Move:
    """The move from the same status by the same mover to `to_status` instead, offered or
    not, such as a Reprint that lands on Waiting on Filament."""
    return next(
        m
        for m in PIPELINE
        if (m.from_status, m.to_status, m.by) == (rule.from_status, to_status, rule.by)
    )


# Where a request's Next to print marks are cleared: it will take no more print jobs.
UNMARKS = (S.DONE, S.FAILED, S.CANCELLED)


def record(
    request: PrintRequest,
    rule: Move,
    *,
    user: User | None,
    note: str,
    now: datetime,
    printer_name: str | None = None,
    token: MachineToken | None = None,
) -> Moved:
    """Make a checked move: one history entry, naming the printer whose job made an
    automatic move, and the request's new status. Done, Failed and Cancelled clear its
    marks."""
    request.history.append(
        RequestHistory(
            kind=HistoryKind.STATUS_CHANGED,
            user=user,
            machine_token=token,
            at=now,
            from_value=request.status.value,
            to_value=rule.to_status.value,
            note=note or None,
            automatic=rule.by is Mover.AUTOMATIC,
            printer_name=printer_name,
        )
    )
    if rule.to_status in UNMARKS:
        request.marks.clear()
    request.status = rule.to_status
    request.updated_at = now
    return Moved(request, rule, user, note)


def make_move(
    request: PrintRequest,
    *,
    expected: RequestStatus,
    to_status: RequestStatus,
    movers: set[Mover],
    user: User | None,
    note: str,
    now: datetime,
    printer_name: str | None = None,
    token: MachineToken | None = None,
) -> Moved:
    """Move the request on, or refuse as `check_move` does."""
    rule, cleaned = check_move(
        request, expected=expected, to_status=to_status, movers=movers, note=note
    )
    return record(
        request, rule, user=user, note=cleaned, now=now, printer_name=printer_name, token=token
    )
