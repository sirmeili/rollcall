"""A collection's last activity, worked out live, never stored (#414): the latest of when it
was created and renamed, when a print job was put in it directly (or moved there) (#419),
when a request was put or moved in (#417), and the end of any print job in it, its
requests' print jobs included. A request's status changes never count."""

from collections.abc import Iterable
from datetime import datetime

from sqlalchemy import func, null, select
from sqlalchemy.orm import Session

from rollcall.db.print_job_models import PrintJob
from rollcall.db.request_models import (
    Collection,
    CollectionPrintJob,
    PrintRequest,
    RequestPrintJob,
)

Latest = Iterable[tuple[int | None, datetime | None, datetime | None]]


def _latest(rows: Latest) -> dict[int, datetime]:
    """The latest of each collection's times, by its id."""
    found: dict[int, datetime] = {}
    for collection_id, *times in rows:
        for at in times:
            if collection_id is not None and at is not None:
                found[collection_id] = max(at, found.get(collection_id, at))
    return found


def _print_jobs(session: Session, ids: list[int]) -> Latest:
    """The latest put-in time or end of the print jobs put in each collection directly."""
    return session.execute(
        select(
            CollectionPrintJob.collection_id,
            func.max(CollectionPrintJob.put_in_at),
            func.max(PrintJob.ended_at),
        )
        .join(PrintJob, PrintJob.id == CollectionPrintJob.print_job_id)
        .where(CollectionPrintJob.collection_id.in_(ids))
        .group_by(CollectionPrintJob.collection_id)
    ).tuples()


def _requests(session: Session, ids: list[int]) -> Latest:
    """The latest time a request was put or moved into each collection."""
    return session.execute(
        select(PrintRequest.collection_id, func.max(PrintRequest.collection_put_in_at), null())
        .where(PrintRequest.collection_id.in_(ids))
        .group_by(PrintRequest.collection_id)
    ).tuples()


def _request_jobs(session: Session, ids: list[int]) -> Latest:
    """The latest end of the print jobs of each collection's requests."""
    return session.execute(
        select(PrintRequest.collection_id, func.max(PrintJob.ended_at), null())
        .join(RequestPrintJob, RequestPrintJob.request_id == PrintRequest.id)
        .join(PrintJob, PrintJob.id == RequestPrintJob.print_job_id)
        .where(PrintRequest.collection_id.in_(ids))
        .group_by(PrintRequest.collection_id)
    ).tuples()


def last_activity(session: Session, collections: list[Collection]) -> dict[int, datetime]:
    """Each collection's last activity, by its id."""
    ids = [c.id for c in collections]
    latest = _latest(
        [
            *_print_jobs(session, ids),
            *_requests(session, ids),
            *_request_jobs(session, ids),
            *((c.id, c.created_at, c.renamed_at) for c in collections),
        ]
    )
    return {c.id: latest[c.id] for c in collections}
