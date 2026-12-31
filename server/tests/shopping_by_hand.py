"""Changes to the shopping list that the Rust front door (`server-rs/`) makes, for tests of what
is still in Python that need one made. Callers own the transaction."""

from sqlalchemy.orm import Session

from rollcall.db.shopping_models import ShoppingListItemRow
from rollcall.services.shopping_list.items import find_item


def set_on_order(session: Session, product_id: int, spools: int) -> None:
    _item(session, product_id).on_order = spools
    session.flush()


def set_size(session: Session, product_id: int, size_g: int) -> None:
    _item(session, product_id).chosen_size_g = size_g
    session.flush()


def dismiss(session: Session, product_id: int, need: int) -> None:
    """Hide the product's item while it needs no more than `need` spools."""
    _item(session, product_id).dismissed_need = need
    session.flush()


def _item(session: Session, product_id: int) -> ShoppingListItemRow:
    item = find_item(session, product_id)
    if item is None:
        item = ShoppingListItemRow(product_id=product_id, on_order=0)
        session.add(item)
    return item
