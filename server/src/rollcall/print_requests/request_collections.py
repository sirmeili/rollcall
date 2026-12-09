"""Requests in collections (ADR-0031): a request is in at most one. Putting one in, moving it
and taking it out each write a request history entry with the collections' names then, by
whom and when; deleting a collection takes its requests out the same way.

Who may is `access.may_put_in`. A collection the caller may not put the request in reads as
one that doesn't exist, refused INVALID, so its existence isn't revealed.
"""

from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.auth import Principal
from rollcall.db.models import User
from rollcall.db.request_models import Collection, PrintRequest, RequestHistory
from rollcall.domain.enums import HistoryKind
from rollcall.print_requests.access import may_put_in, may_put_requests_in
from rollcall.print_requests.collections import NOT_YOUR_COLLECTION
from rollcall.print_requests.refused import Refused

COLLECTION = "collection_id"

NOT_YOURS_TO_COLLECT = "Only its requester, an Editor or an Admin puts a request in a collection."


def _kind(before: Collection | None, after: Collection | None) -> HistoryKind:
    if before is None:
        return HistoryKind.COLLECTION_ADDED
    if after is None:
        return HistoryKind.COLLECTION_REMOVED
    return HistoryKind.COLLECTION_MOVED


def _record(
    request: PrintRequest,
    before: Collection | None,
    after: Collection | None,
    by: User | None,
    now: datetime,
) -> None:
    request.history.append(
        RequestHistory(
            kind=_kind(before, after),
            user=by,
            at=now,
            from_collection=before.name if before is not None else None,
            to_collection=after.name if after is not None else None,
        )
    )


def place(
    session: Session,
    caller: Principal,
    request: PrintRequest,
    collection_id: int | None,
    now: datetime,
) -> None:
    """Put the request in the collection, move it there, or with None take it out. The
    collection it is already in changes nothing. FORBIDDEN for a caller who may not change
    the request's collection; INVALID for a collection they may not put it in."""
    if collection_id == request.collection_id:
        return
    if not may_put_requests_in(caller, request):
        raise Refused.forbidden(NOT_YOURS_TO_COLLECT)
    after = None
    if collection_id is not None:
        after = session.get(Collection, collection_id)
        if after is None or not may_put_in(caller, request, after):
            raise Refused.invalid({COLLECTION: NOT_YOUR_COLLECTION})
    _record(request, request.collection, after, caller.user, now)
    request.collection = after
    request.collection_put_in_at = now if after is not None else None


def take_all_out(session: Session, collection: Collection, by: User, now: datetime) -> None:
    """Take every request out of the collection, as when it is deleted."""
    inside = session.scalars(
        select(PrintRequest).where(PrintRequest.collection_id == collection.id)
    )
    for request in inside:
        _record(request, collection, None, by, now)
        request.collection = None
        request.collection_put_in_at = None
