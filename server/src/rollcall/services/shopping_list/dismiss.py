"""Dismiss sets a shopping list item aside until more of it is needed: it stores the need at
that moment and removes the item's hand-added reasons. Bring back clears the dismissal. Both
go into the shopping list history."""

from datetime import datetime

from sqlalchemy import delete
from sqlalchemy.orm import Session

from rollcall.db.shopping_models import HandReason
from rollcall.domain.enums import ShoppingAction
from rollcall.services.shopping_list import shopping_history
from rollcall.services.shopping_list.items import find_item, item_for
from rollcall.services.shopping_list.read import ShoppingListItem


class NotDismissed(LookupError):
    """The product's item is not dismissed."""


def dismiss(
    session: Session,
    item: ShoppingListItem,
    user_id: int | None,
    now: datetime,
    *,
    machine_token_id: int | None = None,
) -> None:
    """Hide the item while its need stays at or below what it is now."""
    product_id = item.product.id
    item_for(session, product_id).dismissed_need = item.need
    session.execute(delete(HandReason).where(HandReason.product_id == product_id))
    shopping_history.record(
        session,
        product_id,
        ShoppingAction.DISMISSED,
        user_id,
        now,
        spools=item.need,
        machine_token_id=machine_token_id,
    )


def bring_back(
    session: Session,
    product_id: int,
    user_id: int | None,
    now: datetime,
    *,
    machine_token_id: int | None = None,
) -> None:
    """Clear the product's dismissal, so its item shows again whatever its need."""
    row = find_item(session, product_id)
    if row is None or row.dismissed_need is None:
        raise NotDismissed(product_id)
    row.dismissed_need = None
    shopping_history.record(
        session,
        product_id,
        ShoppingAction.BROUGHT_BACK,
        user_id,
        now,
        machine_token_id=machine_token_id,
    )
