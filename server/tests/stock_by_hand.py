"""Changes to the stock that the Rust front door (`server-rs/`) makes, for tests of what is
still in Python that need one made. Callers own the transaction."""

from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.db.models import Event, Product, Spool
from rollcall.db.types import utcnow
from rollcall.domain.enums import EventSource, EventType
from rollcall.services import grams, holds, stock_changes
from rollcall.services.events import append_event, reproject


def add_spool(session: Session, product: Product, received_at: datetime) -> Spool:
    """A spool added by hand, which has no tag yet."""
    spool = Spool(product=product)
    session.add(spool)
    grams.give_fallback_net_weight(session, spool)
    session.flush()
    append_event(session, spool, EventType.RECEIVED, EventSource.UI, received_at)
    return spool


def undo(session: Session, event: Event, when: datetime) -> None:
    """Undo an event. A spool that this takes out of stock lets go of its holds."""
    spool = event.spool
    revert = Event(
        spool=spool,
        type=EventType.REVERT,
        source=EventSource.UI,
        occurred_at=when,
        payload_json={"reverts": str(event.id)},
    )
    session.add(revert)
    session.flush()
    event.reverted_by = revert.id
    reproject(spool)
    session.flush()
    holds.release_gone(session, spool, utcnow())
    stock_changes.changed(session)
