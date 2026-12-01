"""On order: spools of a product bought and on their way. Ordered adds to it, an Editor or
Admin can set it to any number, and each spool's first appearance in stock takes one off
(arrivals). It belongs to the product's item, never to a reason."""

from collections.abc import Collection
from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Product
from rollcall.db.shopping_models import ShoppingListItemRow
from rollcall.domain.enums import ShoppingAction
from rollcall.services.shopping_list import shopping_history
from rollcall.services.shopping_list.items import item_for


def on_order_by_product(session: Session, product_ids: Collection[int]) -> dict[int, int]:
    """Each product's on order, in one query: 0 for a product with no item."""
    found = dict.fromkeys(product_ids, 0)
    query = select(ShoppingListItemRow.product_id, ShoppingListItemRow.on_order).where(
        ShoppingListItemRow.product_id.in_(found)
    )
    for product_id, on_order in session.execute(query):
        found[product_id] = on_order
    return found


def ordered(
    session: Session,
    product: Product,
    spools: int,
    user_id: int | None,
    now: datetime,
    *,
    machine_token_id: int | None = None,
) -> None:
    """Add spools to the product's on order."""
    if spools < 1:
        raise ValueError("order at least one spool")
    item_for(session, product.id).on_order += spools
    shopping_history.record(
        session,
        product.id,
        ShoppingAction.ORDERED,
        user_id,
        now,
        spools=spools,
        machine_token_id=machine_token_id,
    )


def set_on_order(
    session: Session,
    product: Product,
    spools: int,
    user_id: int | None,
    now: datetime,
    *,
    machine_token_id: int | None = None,
) -> None:
    """Replace the product's on order, to fix a typo or a cancelled order."""
    if spools < 0:
        raise ValueError("on order cannot go below 0")
    item_for(session, product.id).on_order = spools
    shopping_history.record(
        session,
        product.id,
        ShoppingAction.ON_ORDER_CHANGED,
        user_id,
        now,
        machine_token_id=machine_token_id,
    )
