"""A collection's last activity, worked out live, never stored (#414): the latest of when it
was created and renamed, and when each of its requests was put or moved in. The end of a
print job in it joins this as it is built; a request's status changes never count."""

from datetime import datetime

from sqlalchemy import func, select
from sqlalchemy.orm import Session

from rollcall.db.request_models import Collection, PrintRequest


def _requests_put_in(session: Session, ids: list[int]) -> dict[int, datetime]:
    """When a request was last put or moved into each collection, by its id."""
    rows = session.execute(
        select(PrintRequest.collection_id, func.max(PrintRequest.collection_put_in_at))
        .where(PrintRequest.collection_id.in_(ids))
        .group_by(PrintRequest.collection_id)
    )
    return {collection_id: at for collection_id, at in rows if collection_id is not None}


def last_activity(session: Session, collections: list[Collection]) -> dict[int, datetime]:
    """Each collection's last activity, by its id."""
    put_in = _requests_put_in(session, [c.id for c in collections])
    return {
        c.id: max(
            c.created_at,
            c.renamed_at or c.created_at,
            put_in.get(c.id) or c.created_at,
        )
        for c in collections
    }
