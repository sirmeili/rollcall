"""Stock changes: Inventory notes that its stock changed, and anything outside Inventory may
react before the change is committed (ADR-0020).

Inventory calls `changed` wherever grams may have come or gone: a spool event or its undo,
a new grams left from the AMS or by hand, a catalog link changing, or a hold released. It
names no one who reacts, so it never imports Print Requests (ADR-0014). The app wires a
reaction to its sessions with `on_change`, and it runs once, in the same session and
transaction, just before a commit that follows a change: whichever thread the session is in.

Print jobs starting and ending are one more trigger (#353): the printer link notes each job
that started or ended with `print_job_changed`, and the reaction wired with `on_print_jobs`
runs first, before the commit, with the jobs in the order they changed. Its own stock
changes (a hold released) then set off the stock reaction in the same commit.

The Rust front door has its own in `server-rs/src/stock.rs`, for the changes it makes. A change to
one is made in both.
"""

from collections.abc import Callable

from sqlalchemy import event
from sqlalchemy.orm import Session, sessionmaker

_CHANGED = "stock_changed"
_PRINT_JOBS = "print_jobs_changed"


def changed(session: Session) -> None:
    """Note that this session changed stock."""
    session.info[_CHANGED] = True


def on_change(
    sessions: sessionmaker[Session], react: Callable[[Session], None]
) -> Callable[[], None]:
    """Run `react` before each commit of these sessions that follows a stock change. Returns
    what unwires it."""

    @event.listens_for(sessions, "before_commit")
    def _react(session: Session) -> None:
        if session.info.pop(_CHANGED, False):
            react(session)

    return lambda: event.remove(sessions, "before_commit", _react)


def print_job_changed(session: Session, job_id: int) -> None:
    """Note that this session started or ended a print job."""
    session.info.setdefault(_PRINT_JOBS, []).append(job_id)


def on_print_jobs(
    sessions: sessionmaker[Session], react: Callable[[Session, list[int]], None]
) -> Callable[[], None]:
    """Run `react` with the print jobs that started or ended before each commit of these
    sessions that follows one. Wire it before `on_change`, so the stock changes it makes
    are reacted to in the same commit. Returns what unwires it."""

    @event.listens_for(sessions, "before_commit")
    def _react(session: Session) -> None:
        job_ids = session.info.pop(_PRINT_JOBS, None)
        if job_ids:
            react(session, job_ids)

    return lambda: event.remove(sessions, "before_commit", _react)
