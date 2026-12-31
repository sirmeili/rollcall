"""The inventory, for the MCP endpoint's stock lookup. The routes that show the stock are in the
Rust front door (`server-rs/src/inventory.rs`, `products/` and `spools/`)."""

from sqlalchemy.orm import Session

from rollcall.api.read_schemas import ProductSummary
from rollcall.api.views import product_summary
from rollcall.services import holds, queries, shopping_list


def get_inventory(session: Session) -> list[ProductSummary]:
    """What `GET /api/v1/inventory` gives: spool counts per product, by name, with low-stock
    flags, each open spool's remaining % and the product's grams not held."""
    items = queries.inventory(session)
    ids = [item.product.id for item in items]
    grams = holds.product_grams(session, ids)
    on_order = shopping_list.on_order_by_product(session, ids)
    return [
        product_summary(item, grams[i], on_order[i]) for item, i in zip(items, ids, strict=True)
    ]
