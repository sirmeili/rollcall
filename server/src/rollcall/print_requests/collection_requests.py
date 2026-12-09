"""The requests in a collection, as its page lists them (ADR-0031): each one's title, status
and requester, for anyone who sees the collection, the owner included when the request is
someone else's. Only those who may see the request itself open it."""

from dataclasses import dataclass

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.auth import Principal
from rollcall.db.request_models import Collection, PrintRequest
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests.access import may_see


@dataclass(frozen=True)
class CollectionRequest:
    id: int
    title: str
    status: RequestStatus
    # The requester's username.
    requester: str
    # Open the request: its requester, Editors and Admins.
    can_open: bool


def requests_in(
    session: Session, caller: Principal, collection: Collection
) -> list[CollectionRequest]:
    """The collection's requests, the last put in first."""
    found = session.scalars(
        select(PrintRequest)
        .where(PrintRequest.collection_id == collection.id)
        .order_by(PrintRequest.collection_put_in_at.desc(), PrintRequest.id.desc())
    )
    return [
        CollectionRequest(
            id=request.id,
            title=request.title,
            status=request.status,
            requester=request.requester.username,
            can_open=may_see(caller, request),
        )
        for request in found
    ]
