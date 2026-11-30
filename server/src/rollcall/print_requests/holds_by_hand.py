"""**Holds by hand**: an Admin changes a request's holds while it is Approved, Waiting on
Filament or Queued: a choice's grams (holding them again), a hold's spool or grams, a hold
on any Sealed or Open spool (of another product, say, for a similar color), or no hold. A
hold by hand takes no more than the spool has available, unless its grams are unknown. Each
change names the status it expects, releases what it replaces as `changed`, writes one
`holds_changed` entry, sends no email, and checks the request again: it moves to Queued once
covered, but takes no more holds until a later retry, so the change isn't undone. A request
whose holds were changed by hand in this transaction is only checked by the retry its change
sets off; later retries treat it as any other.
"""

from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.db.models import MachineToken, Spool, SpoolHold, User
from rollcall.db.request_models import FilamentChoice, PrintRequest, RequestHistory
from rollcall.domain.enums import HistoryKind, ReleaseReason, RequestStatus
from rollcall.print_requests import filament, filament_retry, pipeline
from rollcall.print_requests.refused import Refused
from rollcall.services import holds

# Who changes the holds: a signed-in user, or a machine token (ADR-0028).
type By = tuple[User | None, MachineToken | None]

NOT_NOW = "Holds can be changed only while a request is Approved, Waiting on Filament or Queued."
_SPOOL = "spool_id"
_NOT_ON_THE_SHELF = "Choose a Sealed or Open spool."
_NO_SUCH_CHOICE = "no such filament choice"
_NO_SUCH_HOLD = "no such hold"


def _changing(request: PrintRequest, expected: RequestStatus) -> None:
    if request.status != expected:
        raise Refused.stale(pipeline.STALE)
    if request.status not in pipeline.HOLDING:
        raise Refused.forbidden(NOT_NOW)


def _changed(session: Session, request: PrintRequest, by: By, now: datetime) -> None:
    """Record the change, by the person or machine token, and check the request again,
    without holding more for it: in this transaction, the retry that a release sets off only
    checks it too."""
    user, token = by
    request.history.append(
        RequestHistory(kind=HistoryKind.HOLDS_CHANGED, user=user, machine_token=token, at=now)
    )
    request.updated_at = now
    filament_retry.changed_by_hand(session, request)
    session.flush()
    filament_retry.check(session, request, now)
    session.flush()


def _grams(grams: int) -> None:
    if not filament.grams_in_range(grams):
        raise Refused.invalid({filament.GRAMS: filament.GRAMS_RANGE})


def _choice_of(request: PrintRequest, choice_id: int) -> FilamentChoice:
    found = next((c for c in request.choices if c.id == choice_id), None)
    if found is None:
        raise Refused.not_found(_NO_SUCH_CHOICE)
    return found


def set_grams(
    session: Session,
    request: PrintRequest,
    choice_id: int,
    *,
    expected: RequestStatus,
    grams: int,
    by: By,
    now: datetime,
) -> None:
    """Give the choice new grams and hold them again, as Approve does."""
    _changing(request, expected)
    choice = _choice_of(request, choice_id)
    _grams(grams)
    holds.release(session, filament.holder(choice), ReleaseReason.CHANGED, now)
    choice.grams = grams
    holds.place(session, filament.holder(choice), filament.product_id(session, choice), grams, now)
    _changed(session, request, by, now)


def _hold_of(session: Session, request: PrintRequest, hold_id: int) -> SpoolHold:
    """The request's hold; refused STALE when it was released since (changed by someone else)."""
    found = session.get(SpoolHold, hold_id)
    choices = {filament.holder(c) for c in request.choices}
    if found is None or holds.Holder(found.holder_type, found.holder_id) not in choices:
        raise Refused.not_found(_NO_SUCH_HOLD)
    if found.released_at is not None:
        raise Refused.stale(pipeline.STALE)
    return found


def _hold_by_hand(
    session: Session, choice: FilamentChoice, spool_id: int, grams: int, now: datetime
) -> None:
    """Hold grams of a Sealed or Open spool for the choice, no more than it has available
    (any amount when its grams are unknown)."""
    _grams(grams)
    spool = session.get(Spool, spool_id)
    if spool is None or spool.state not in holds.IN_STOCK:
        raise Refused.invalid({_SPOOL: _NOT_ON_THE_SHELF})
    spool_available = holds.spool_available(session, spool)
    if spool_available is not None and grams > spool_available:
        raise Refused.invalid(
            {filament.GRAMS: f"This spool has about {spool_available:,} g available."}
        )
    holds.hold(session, filament.holder(choice), spool, grams, now)


def add_hold(
    session: Session,
    request: PrintRequest,
    choice_id: int,
    *,
    expected: RequestStatus,
    spool_id: int,
    grams: int,
    by: By,
    now: datetime,
) -> None:
    """Hold grams of a spool, of any product, for the choice."""
    _changing(request, expected)
    _hold_by_hand(session, _choice_of(request, choice_id), spool_id, grams, now)
    _changed(session, request, by, now)


def change_hold(
    session: Session,
    request: PrintRequest,
    hold_id: int,
    *,
    expected: RequestStatus,
    spool_id: int,
    grams: int,
    by: By,
    now: datetime,
) -> None:
    """Replace one of the request's holds with grams of a spool: the same spool or another."""
    _changing(request, expected)
    found = _hold_of(session, request, hold_id)
    choice = _choice_of(request, found.holder_id)
    holds.release_hold(session, found, ReleaseReason.CHANGED, now)
    _hold_by_hand(session, choice, spool_id, grams, now)
    _changed(session, request, by, now)


def remove_hold(
    session: Session,
    request: PrintRequest,
    hold_id: int,
    *,
    expected: RequestStatus,
    by: By,
    now: datetime,
) -> None:
    """Release one of the request's holds."""
    _changing(request, expected)
    holds.release_hold(session, _hold_of(session, request, hold_id), ReleaseReason.CHANGED, now)
    _changed(session, request, by, now)
