"""Spools an Editor or Admin puts on the list by hand: each is a hand-added reason on the
product's one item. Adding one goes into the shopping list history.

The Rust front door has the same in `server-rs/src/shopping_list/edit.rs`, which also removes
them. A change to one is made in both."""

from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.db.models import Product
from rollcall.db.shopping_models import HandReason
from rollcall.domain.enums import ShoppingAction
from rollcall.services.shopping_list import shopping_history


def add_by_hand(
    session: Session,
    product: Product,
    spools: int,
    user_id: int | None,
    now: datetime,
    *,
    machine_token_id: int | None = None,
) -> HandReason:
    """Add spools to the product's item, as a reason of their own. A product already on the
    list gets another reason, never a second item."""
    reason = HandReason(
        product_id=product.id,
        spools=spools,
        user_id=user_id,
        machine_token_id=machine_token_id,
        at=now,
    )
    session.add(reason)
    shopping_history.record(
        session,
        product.id,
        ShoppingAction.ADDED_BY_HAND,
        user_id,
        now,
        spools=spools,
        machine_token_id=machine_token_id,
    )
    return reason
