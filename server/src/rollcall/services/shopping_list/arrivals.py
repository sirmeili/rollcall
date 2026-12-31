"""Arrivals: each spool takes one off its product's on order the first time it appears in
stock, whichever way it came (a Received from a scan or the web app, a placeholder added by
hand, a spool first seen by the AMS). The event log calls this on every append.
Arrivals are not shopping list history.

The Rust front door has the same in `server-rs/src/shopping_list/arrivals.rs`, which also gives
the one back on an undo. A change to one is made in both.
"""

from sqlalchemy.orm import Session

from rollcall.db.models import Event, Spool
from rollcall.domain.enums import SpoolState
from rollcall.services.shopping_list.items import find_item

IN_STOCK = {SpoolState.SEALED, SpoolState.OPEN}


def appended(session: Session, spool: Spool, event: Event, before: SpoolState | None) -> None:
    """The event was appended to a spool that was in `before` state. If it brought a spool
    never counted from no state into stock, count it, and take one off on order if any."""
    if spool.arrival_counted or before is not None or spool.state not in IN_STOCK:
        return
    spool.arrival_counted = True
    item = find_item(session, spool.product_id)
    if item is not None and item.on_order > 0:
        item.on_order -= 1
        spool.arrival_event_id = event.id
