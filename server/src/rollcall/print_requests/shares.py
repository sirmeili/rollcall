"""A request's holds shrink as its print jobs finish (#354).

Each of the request's holds has a **share**: its grams when the job count was set, over the
jobs still to print then, rounded up. It is set when the request is marked Next to print and
whenever its job count is set, so rounding never leaves grams behind. A hold placed since
(by the retry, or by hand) gets its share at the first finish that needs it, the same way.

Each finished job takes each hold's share off it, never below 0, and keeps what it took
(`TakenShare`). What the current attempt's finished jobs took is no longer wanted: the
choice's grams still to print are its grams less that (`filament.short`). A failed job, or one
whose end wasn't seen, takes nothing. Unlinking a finished job, or correcting it to failed,
puts back what it took (#355).

A job's estimate (`usage`) is its share of the holds on each product: `by_product`.
"""

from collections import defaultdict
from math import ceil

from sqlalchemy.orm import Session

from rollcall.db.models import SpoolHold
from rollcall.db.request_models import HoldShare, PrintRequest, RequestPrintJob, TakenShare
from rollcall.print_requests import filament
from rollcall.services import holds


def _active(session: Session, request: PrintRequest) -> list[SpoolHold]:
    return [
        hold
        for choice in request.choices
        for hold in holds.active_holds(session, filament.holder(choice))
    ]


def _share(hold: SpoolHold, jobs_left: int) -> int:
    return ceil(hold.grams / max(jobs_left, 1))


def set_shares(session: Session, request: PrintRequest, jobs_left: int) -> None:
    """Set each of the request's holds' shares over the jobs still to print."""
    for hold in _active(session, request):
        found = session.get(HoldShare, hold.id)
        if found is None:
            session.add(HoldShare(hold=hold, grams=_share(hold, jobs_left)))
        else:
            found.grams = _share(hold, jobs_left)
    session.flush()


def take(session: Session, link: RequestPrintJob, jobs_left: int) -> None:
    """Take each of the request's holds' shares off it for a finished job; `jobs_left`
    counts this one."""
    for hold in _active(session, link.request):
        found = session.get(HoldShare, hold.id)
        if found is None:
            found = HoldShare(hold=hold, grams=_share(hold, jobs_left))
            session.add(found)
        taken = holds.shrink(session, hold, found.grams)
        if taken:
            link.taken.append(TakenShare(hold=hold, grams=taken))
    session.flush()


def put_back(session: Session, link: RequestPrintJob) -> None:
    """Put back what a job's finish took off the request's holds (#355): onto each hold
    still active. A hold released since (changed by hand) gets nothing back; the request's
    grams still to print grow by its share all the same, and the retry holds them."""
    for taken in link.taken:
        if taken.hold.released_at is None:
            holds.grow(session, taken.hold, taken.grams)
    link.taken.clear()
    session.flush()


def by_product(session: Session, request: PrintRequest, jobs_left: int) -> dict[int, int]:
    """The share of the request's holds one job takes, by the held spools' product: each
    hold's share, or for a hold without one yet, its grams over `jobs_left`."""
    found: dict[int, int] = defaultdict(int)
    for hold in _active(session, request):
        share = session.get(HoldShare, hold.id)
        found[hold.spool.product_id] += share.grams if share else _share(hold, jobs_left)
    return dict(found)
