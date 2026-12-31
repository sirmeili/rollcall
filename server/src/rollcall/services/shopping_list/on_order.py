"""On order: spools of a product bought and on their way. The Rust front door changes it
(`server-rs/src/shopping_list/edit.rs`), and each spool's first appearance in stock takes one off
(arrivals). It belongs to the product's item, never to a reason."""

from collections.abc import Collection

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.shopping_models import ShoppingListItemRow


def on_order_by_product(session: Session, product_ids: Collection[int]) -> dict[int, int]:
    """Each product's on order, in one query: 0 for a product with no item."""
    found = dict.fromkeys(product_ids, 0)
    query = select(ShoppingListItemRow.product_id, ShoppingListItemRow.on_order).where(
        ShoppingListItemRow.product_id.in_(found)
    )
    for product_id, on_order in session.execute(query):
        found[product_id] = on_order
    return found
