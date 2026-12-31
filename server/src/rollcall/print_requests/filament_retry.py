"""**The retry when stock changes** (ADR-0020): Approved and Waiting on Filament requests are
retried in Active-tab order: each short choice takes more holds, and a request with every
choice covered moves to Queued automatically, with no user and no email. A Queued request is
never moved back, unless it is between print jobs (#354): then a short choice takes more
holds, and one still short sends it to Waiting on Filament, automatically, with no email.
Any other Queued request that becomes short shows how short it is. An over-held spool's grams
left go to the requests in the same order (`filament.short`).

**Between print jobs** (#354), a choice wants its grams less what the current attempt's
finished print jobs took off its holds (`shares`).

The Rust front door has the same in `server-rs/src/print_requests/reaction.rs`, for
the changes to stock that it makes. A change to one is made in both.
"""

from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.request_models import FilamentChoice, PrintRequest
from rollcall.db.types import utcnow
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests import filament, pipeline
from rollcall.print_requests.pipeline import Mover
from rollcall.print_requests.read import sort_key
from rollcall.services import holds
from rollcall.services.made_by import MadeBy

# Where a request waits for filament, and is retried when stock changes.
_WAITING = (RequestStatus.APPROVED, RequestStatus.WAITING_ON_FILAMENT)

# The session's requests whose holds were changed by hand, which its retry only checks.
_CHANGED_BY_HAND = "holds_changed_by_hand"


def changed_by_hand(session: Session, request: PrintRequest) -> None:
    """Note that the request's holds were changed by hand in this transaction, so its retry
    only checks it."""
    session.info.setdefault(_CHANGED_BY_HAND, set()).add(request.id)


def _wanted(request: PrintRequest) -> list[FilamentChoice] | None:
    """The choices of a request waiting for filament whose choices all have grams; else None
    (approved before grams were asked, or not waiting)."""
    if request.status not in _WAITING:
        return None
    if any(c.grams is None for c in request.choices):
        return None
    return list(request.choices)


def _covered(session: Session, wanted: list[FilamentChoice]) -> bool:
    short_by_choice = filament.short(session)
    return all(short_by_choice[c.id] == 0 for c in wanted)


def _hold_more(
    session: Session,
    wanted: list[FilamentChoice],
    now: datetime,
    also: PrintRequest | None = None,
) -> bool:
    """Hold more for each short choice, toward its grams; whether every choice is covered."""
    short_by_choice = filament.short(session, also)
    covered = True
    for choice in wanted:
        missing = short_by_choice[choice.id]
        if missing:
            found = filament.product_id(session, choice)
            missing = holds.place(session, filament.holder(choice), found, missing, now).short
        covered = covered and missing == 0
    return covered


def _queue(request: PrintRequest, now: datetime) -> None:
    _wait_or_queue(request, RequestStatus.QUEUED, now)


def _wait_or_queue(request: PrintRequest, to_status: RequestStatus, now: datetime) -> None:
    pipeline.make_move(
        request,
        expected=request.status,
        to_status=to_status,
        movers={Mover.AUTOMATIC},
        by=MadeBy(),
        note="",
        now=now,
    )


def _between_jobs(request: PrintRequest) -> bool:
    """Whether a Queued request has a print job in its current attempt: it is between jobs."""
    attempt = pipeline.attempt(request)
    return request.status is RequestStatus.QUEUED and any(
        link.attempt == attempt for link in request.print_jobs
    )


def between_jobs(session: Session, request: PrintRequest, now: datetime) -> RequestStatus:
    """Where a Printing request goes once none of its print jobs runs: Queued when its
    grams still to print are covered, holding more for any short choice, else Waiting on
    Filament (#354)."""
    wanted = [c for c in request.choices if c.grams is not None]
    if _hold_more(session, wanted, now, also=request):
        return RequestStatus.QUEUED
    return RequestStatus.WAITING_ON_FILAMENT


def retry(session: Session) -> None:
    """Retry the requests waiting for filament, and the Queued ones between print jobs, in
    Active-tab order, after stock changed. A request whose choices have no grams yet
    (approved before grams were asked) is left. A request whose holds were changed by hand
    in this transaction is only checked, so the retry its change set off doesn't undo it;
    later retries treat it as any other."""
    now = utcnow()
    by_hand: set[int] = session.info.pop(_CHANGED_BY_HAND, set())
    statuses = (*_WAITING, RequestStatus.QUEUED)
    found = session.scalars(select(PrintRequest).where(PrintRequest.status.in_(statuses)))
    for request in sorted(found, key=sort_key):
        if request.status is RequestStatus.QUEUED:
            if request.id not in by_hand and _between_jobs(request):
                _recheck(session, request, now)
        elif request.id in by_hand:
            check(session, request, now)
        else:
            _retry_one(session, request, now)
    session.flush()


def _retry_one(session: Session, request: PrintRequest, now: datetime) -> None:
    """Hold more for a request waiting for filament, and queue it once every choice is
    covered."""
    wanted = _wanted(request)
    if wanted is not None and _hold_more(session, wanted, now):
        _queue(request, now)


def _recheck(session: Session, request: PrintRequest, now: datetime) -> None:
    """Hold more for a Queued request between print jobs whose grams still to print are short,
    and send it to Waiting on Filament when they still are (#354)."""
    wanted = [c for c in request.choices if c.grams is not None]
    if not _hold_more(session, wanted, now):
        _wait_or_queue(request, RequestStatus.WAITING_ON_FILAMENT, now)


def check(session: Session, request: PrintRequest, now: datetime) -> None:
    """Queue a request waiting for filament once every choice is covered, without holding
    more for it; nothing for any other request."""
    wanted = _wanted(request)
    if wanted is not None and _covered(session, wanted):
        _queue(request, now)
