"""The requests in a collection, as its page lists them (ADR-0031): each one's title, status,
requester and filament cost, for anyone who sees the collection, the owner included when the request is
someone else's. Only those who may see the request itself open it."""

from dataclasses import dataclass

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.auth import Principal
from rollcall.db.request_models import Collection, PrintRequest
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests.access import may_see
from rollcall.services.filament_cost import Tally, added_up
from rollcall.services.job_costs import job_costs


@dataclass(frozen=True)
class CollectionRequest:
    id: int
    title: str
    status: RequestStatus
    # The requester's username.
    requester: str
    # Open the request: its requester, Editors and Admins.
    can_open: bool
    # Its print jobs' filament costs added up over every attempt, as on the request's own
    # page (ADR-0029); None until one has ended.
    filament_cost: Tally | None


def requests_in(
    session: Session, caller: Principal, collection: Collection
) -> list[CollectionRequest]:
    """The collection's requests, the last put in first."""
    found = session.scalars(
        select(PrintRequest)
        .where(PrintRequest.collection_id == collection.id)
        .order_by(PrintRequest.collection_put_in_at.desc(), PrintRequest.id.desc())
    ).all()
    costs = job_costs(
        session, [link.print_job_id for request in found for link in request.print_jobs]
    )
    return [
        CollectionRequest(
            id=request.id,
            title=request.title,
            status=request.status,
            requester=request.requester.username,
            can_open=may_see(caller, request),
            filament_cost=added_up(
                costs[link.print_job_id]
                for link in request.print_jobs
                if link.print_job_id in costs
            ),
        )
        for request in found
    ]
