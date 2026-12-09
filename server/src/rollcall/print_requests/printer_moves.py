"""Print Requests' reaction to print jobs starting and ending (#353), wired at start onto the
app's sessions (ADR-0020).

It runs before the commit of the printer link's own transaction, in its thread and session,
and makes the moves in `printing`. The moves that notify the requester (the first to
Printing in an attempt, and Done) are sent once that transaction has committed, built in a
session of their own; nothing is sent when it rolls back.
"""

from collections.abc import Callable

from sqlalchemy import event
from sqlalchemy.orm import Session, sessionmaker

from rollcall.db.request_models import PrintRequest
from rollcall.db.types import utcnow
from rollcall.notifications.notification import Notification
from rollcall.notifications.notifier import Notifier
from rollcall.print_requests import notifications, printing
from rollcall.print_requests.pipeline import Move, Moved
from rollcall.services import stock_changes

# The moves to notify once the session commits: the request's ID and the move.
_TO_NOTIFY = "printer_moves_to_notify"


def wire(
    sessions: sessionmaker[Session], notifier: Callable[[], Notifier | None]
) -> Callable[[], None]:
    """React to print jobs on these sessions, and send what the moves notify with the
    notifier, once there is one. Returns what unwires it all."""

    def react(session: Session, job_ids: list[int]) -> None:
        moved = printing.print_jobs_changed(session, job_ids, utcnow())
        if moved:
            pending = session.info.setdefault(_TO_NOTIFY, [])
            pending.extend((m.request.id, m.move) for m in moved)

    unwire_react = stock_changes.on_print_jobs(sessions, react)

    @event.listens_for(sessions, "after_commit")
    def _send(session: Session) -> None:
        pending: list[tuple[int, Move]] = session.info.pop(_TO_NOTIFY, [])
        found = notifier()
        if not pending or found is None:
            return
        with sessions() as fresh:
            found.send(fresh, lambda: _build(fresh, pending))

    @event.listens_for(sessions, "after_rollback")
    def _drop(session: Session) -> None:
        session.info.pop(_TO_NOTIFY, None)

    def unwire() -> None:
        unwire_react()
        event.remove(sessions, "after_commit", _send)
        event.remove(sessions, "after_rollback", _drop)

    return unwire


def _build(session: Session, pending: list[tuple[int, Move]]) -> list[Notification]:
    return [
        notification
        for request_id, move in pending
        for notification in notifications.request_moved(
            Moved(session.get_one(PrintRequest, request_id), move, None)
        )
    ]
