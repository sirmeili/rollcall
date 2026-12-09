"""Values shared by the database, the state machine and the API."""

from enum import StrEnum


class SpoolState(StrEnum):
    SEALED = "sealed"
    OPEN = "open"
    EMPTY = "empty"


class EventType(StrEnum):
    RECEIVED = "received"
    OPENED = "opened"
    EMPTY = "empty"
    REVERT = "revert"


class EventSource(StrEnum):
    SCANNER = "scanner"
    UI = "ui"
    AMS = "ams"
    MACHINE_TOKEN = "machine_token"  # noqa: S105 - a source, not a secret


# Sources of actions recorded by hand over REST, by a person or a machine token, rather than
# by a scan or the AMS.
BY_HAND = frozenset({EventSource.UI, EventSource.MACHINE_TOKEN})


class JobState(StrEnum):
    """A running or just-ended print job's state, as its printer last reported it: Bambu's
    PREPARE, RUNNING, PAUSE, FINISH and FAILED (`printer.job_report`)."""

    PREPARING = "preparing"
    PRINTING = "printing"
    PAUSED = "paused"
    FINISHED = "finished"
    FAILED = "failed"


class PrintJobResult(StrEnum):
    """How a print job ended. A job still running has no result."""

    FINISHED = "finished"
    FAILED = "failed"
    # Replaced by another job, or gone, without a report showing how it ended.
    END_NOT_SEEN = "end_not_seen"


class UsageSource(StrEnum):
    """Where the grams a print job used on a spool came from (#356)."""

    # The drop in the AMS's remaining % over the job, times the spool's net weight.
    AMS = "ams"
    # The job's share of its request's holds on the spool's product.
    ESTIMATE = "estimate"
    # Neither: an unlinked job on a spool the AMS doesn't measure. No grams.
    UNKNOWN = "unknown"
    # Set by hand by an Editor or Admin.
    ADMIN = "admin"


class Role(StrEnum):
    """Web app roles. Each role can do everything the roles before it can."""

    VIEWER = "viewer"
    EDITOR = "editor"
    ADMIN = "admin"

    @property
    def rank(self) -> int:
        return list(Role).index(self)

    def allows(self, needed: "Role") -> bool:
        return self.rank >= needed.rank


class Priority(StrEnum):
    """How soon a print request is wanted, most pressing first."""

    URGENT = "urgent"
    NORMAL = "normal"
    NO_RUSH = "no_rush"

    @property
    def rank(self) -> int:
        return list(Priority).index(self)


class ReleaseReason(StrEnum):
    """Why a hold was released."""

    DONE = "done"
    FAILED = "failed"
    CANCELLED = "cancelled"
    # The spool became Empty or Unknown.
    SPOOL_GONE = "spool_gone"
    # Replaced by a hand change or new grams.
    CHANGED = "changed"


class RequestStatus(StrEnum):
    """Where a print request is. While it goes ahead: Submitted to Picked Up. When it stops:
    Rejected, Cancelled or Failed. The moves between them are in print_requests/pipeline.py."""

    SUBMITTED = "submitted"
    APPROVED = "approved"
    WAITING_ON_FILAMENT = "waiting_on_filament"
    QUEUED = "queued"
    PRINTING = "printing"
    DONE = "done"
    PICKED_UP = "picked_up"
    REJECTED = "rejected"
    CANCELLED = "cancelled"
    FAILED = "failed"

    @property
    def closed(self) -> bool:
        """Picked Up, Rejected and Cancelled; every other status, Failed too, is open."""
        return self in (RequestStatus.PICKED_UP, RequestStatus.REJECTED, RequestStatus.CANCELLED)


class HistoryKind(StrEnum):
    """What one request history entry records."""

    SUBMITTED = "submitted"
    EDITED = "edited"
    PRIORITY_CHANGED = "priority_changed"
    STATUS_CHANGED = "status_changed"
    PHOTO_ADDED = "photo_added"
    PHOTO_REMOVED = "photo_removed"
    # An Admin changed its holds by hand.
    HOLDS_CHANGED = "holds_changed"
    # Marked Next to print on a printer (`to_value`: the printer's name).
    NEXT_TO_PRINT = "next_to_print"
    # Its mark on a printer (`to_value`) was replaced by another request's.
    UNMARKED = "unmarked"
    # Its job count for the current attempt changed (`from_value` to `to_value`).
    JOB_COUNT_CHANGED = "job_count_changed"
    # A print job was linked to it afterwards, or unlinked (`to_value`: the job's name;
    # `printer_name`: its printer's, as it was).
    JOB_LINKED = "job_linked"
    JOB_UNLINKED = "job_unlinked"
    # One of its print jobs' results was corrected by hand (`from_value` to `to_value`).
    RESULT_CORRECTED = "result_corrected"
    # Put in a collection (`to_collection`), moved from one to another (`from_collection` to
    # `to_collection`), or taken out of one (`from_collection`), deleting it included.
    COLLECTION_ADDED = "collection_added"
    COLLECTION_MOVED = "collection_moved"
    COLLECTION_REMOVED = "collection_removed"


class ModelFileKind(StrEnum):
    """What a print request's model file is, judged from its contents."""

    THREE_MF = "3mf"
    STL = "stl"


class ModelSource(StrEnum):
    """What a print request has for its model: a file, a link, both, or only its notes."""

    FILE = "file"
    LINK = "link"
    BOTH = "both"
    NOTES_ONLY = "notes"


class ChoiceKind(StrEnum):
    """What a filament choice is: an in-stock product or a catalog color."""

    PRODUCT = "product"
    CATALOG_COLOR = "catalog_color"


class ShoppingAction(StrEnum):
    """What one shopping list history entry records."""

    ADDED_BY_HAND = "added_by_hand"
    REMOVED_BY_HAND = "removed_by_hand"
    SUGGESTED = "suggested"
    SUGGESTION_ADDED = "suggestion_added"
    SUGGESTION_DISMISSED = "suggestion_dismissed"
    ORDERED = "ordered"
    ON_ORDER_CHANGED = "on_order_changed"
    DISMISSED = "dismissed"
    BROUGHT_BACK = "brought_back"
    SIZE_CHANGED = "size_changed"
    # A possible duplicate's Same product made two products one.
    SAME_PRODUCT = "same_product"


class SuggestionStatus(StrEnum):
    """Where a Viewer's suggestion is: waiting for an Editor or Admin, or decided."""

    OPEN = "open"
    ADDED = "added"
    DISMISSED = "dismissed"


class DuplicateState(StrEnum):
    """Where a possible duplicate in Review is: waiting for a person, or decided."""

    OPEN = "open"
    SAME_PRODUCT = "same_product"
    KEPT_SEPARATE = "kept_separate"


class NotificationKind(StrEnum):
    """What a notification is about, in the order the Account page lists them. Who may
    choose each, and its defaults, are in notifications/kinds.py."""

    NEW_REQUEST = "new_request"
    REQUEST_UPDATE = "request_update"
    NEW_PHOTO = "new_photo"
    LOW_STOCK = "low_stock"
    SUGGESTION = "suggestion"
    NEARLY_OUT = "nearly_out"
    ALMOST_GONE = "almost_gone"
    BACKUP_FAILED = "backup_failed"


class Channel(StrEnum):
    """How a notification reaches a person."""

    EMAIL = "email"
    # A phone notification, to each of the user's phones that registered for them.
    PHONE = "phone"


class PushRoute(StrEnum):
    """How a user's phone gets its phone notifications."""

    # RFC 8030 Web Push, through a UnifiedPush distributor such as ntfy.
    WEB_PUSH = "web_push"
    # Google's push service, Firebase Cloud Messaging (HTTP v1), for the google app flavor.
    FCM = "fcm"
