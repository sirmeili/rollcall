"""Spools an Editor or Admin puts on the list by hand: each is a hand-added reason on the
product's one item. Adding and removing one go into the shopping list history."""

from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.db.models import Product
from rollcall.db.shopping_models import HandReason
from rollcall.domain.enums import ShoppingAction
from rollcall.services.shopping_list import shopping_history


class NoSuchReason(LookupError):
    """No hand-added reason has this ID."""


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
    reason = new_reason(session, product, spools, user_id, now, machine_token_id=machine_token_id)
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


def new_reason(
    session: Session,
    product: Product,
    spools: int,
    user_id: int | None,
    now: datetime,
    *,
    machine_token_id: int | None = None,
) -> HandReason:
    """The hand-added reason alone, for a caller that records its own shopping list history."""
    reason = HandReason(
        product_id=product.id,
        spools=spools,
        user_id=user_id,
        machine_token_id=machine_token_id,
        at=now,
    )
    session.add(reason)
    return reason


def remove_hand_reason(
    session: Session,
    reason_id: int,
    user_id: int | None,
    now: datetime,
    *,
    machine_token_id: int | None = None,
) -> None:
    reason = session.get(HandReason, reason_id)
    if reason is None:
        raise NoSuchReason(reason_id)
    session.delete(reason)
    shopping_history.record(
        session,
        reason.product_id,
        ShoppingAction.REMOVED_BY_HAND,
        user_id,
        now,
        spools=reason.spools,
        machine_token_id=machine_token_id,
    )
