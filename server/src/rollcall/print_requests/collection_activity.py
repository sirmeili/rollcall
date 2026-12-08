"""A collection's last activity, worked out live, never stored (#414): the latest of when it
was created and renamed. Putting requests and print jobs in, and the end of a print job in
it, join this as they are built; a request's status changes never count."""

from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.db.request_models import Collection


def last_activity(_session: Session, collections: list[Collection]) -> dict[int, datetime]:
    """Each collection's last activity, by its id."""
    return {c.id: max(c.created_at, c.renamed_at or c.created_at) for c in collections}
