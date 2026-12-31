"""The notification print requests send: Request update to the requester when a move
notifies them (the pipeline's `emails_requester`). It is about the request's page. New request, to
Editors and Admins, and New photo are the Rust front door's, which also sends Request update for the
moves it makes: a change to that is made in both (`server-rs/src/print_requests/notices.rs`).

Who gets it, on each channel, is the notification resolver's to say
(notifications/recipients.py): it applies the role, the person's notification settings, a
disabled account and that no one is told about what they did themselves.
"""

from rollcall.db.request_models import PrintRequest
from rollcall.domain.enums import NotificationKind, RequestStatus
from rollcall.notifications.notification import Notification
from rollcall.print_requests.pipeline import Moved

# The subject and the one sentence saying what happened, for each status a move that
# emails the requester leads to.
MOVE_WORDING: dict[RequestStatus, tuple[str, str]] = {
    RequestStatus.APPROVED: (
        "Your print request was approved: {title}",
        'Your print request "{title}" was approved.',
    ),
    RequestStatus.REJECTED: (
        "Your print request was rejected: {title}",
        'Your print request "{title}" was rejected.',
    ),
    RequestStatus.WAITING_ON_FILAMENT: (
        "Your print request is waiting on filament: {title}",
        'Your print request "{title}" is waiting on filament.',
    ),
    RequestStatus.PRINTING: (
        "Your print request is printing: {title}",
        'Your print request "{title}" is printing.',
    ),
    RequestStatus.DONE: ("Your print is done: {title}", 'Your print "{title}" is done.'),
    RequestStatus.FAILED: ("Your print failed: {title}", 'Your print "{title}" failed.'),
    RequestStatus.CANCELLED: (
        "Your print request was cancelled: {title}",
        'Your print request "{title}" was cancelled.',
    ),
}
# Added to the Approved email: where the request went straight after.
THEN_WORDING = {
    RequestStatus.QUEUED: "It's queued.",
    RequestStatus.WAITING_ON_FILAMENT: "It's waiting on filament.",
}
OPEN = "Open the request"


def request_moved(moved: Moved) -> list[Notification]:
    """The requester's Request update about a move, if the move notifies them."""
    request = moved.request
    if not moved.move.emails_requester:
        return []
    subject, sentence = MOVE_WORDING[moved.move.to_status]
    if moved.then is not None:
        sentence = f"{sentence} {THEN_WORDING[moved.then]}"
    label = "Reason" if moved.move.needs_reason else "Note"
    return [
        Notification(
            NotificationKind.REQUEST_UPDATE,
            subject=subject.format(title=_one_line(request.title)),
            sentence=sentence.format(title=request.title),
            path=_path(request),
            link_text=OPEN,
            details=((label, moved.note),) if moved.note else (),
            actor=moved.user,
            # Only the requester may be told.
            among=(request.requester,),
            have_requests=True,
        )
    ]


def _path(request: PrintRequest) -> str:
    return f"/requests/{request.id}"


def _one_line(text: str) -> str:
    """Text for a header, which can't hold a line break."""
    return " ".join(text.split())
