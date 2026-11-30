"""Stock tools: what is on the shelf, as the inventory read gives it."""

from pydantic import BaseModel, Field

from rollcall.api import stock
from rollcall.api.read_schemas import ProductDetail, ProductSummary
from rollcall.domain.enums import Role
from rollcall.mcp_server.tool import Tool, ToolCall


class StockQuery(BaseModel):
    query: str = Field(
        min_length=1,
        max_length=100,
        description="Words to find, such as 'white PETG'. A product matches when its name, "
        "material or color (name or RRGGBB hex code) has every word.",
    )


def _matches(product: ProductDetail, query: str) -> bool:
    text = f"{product.display_name} {product.filament_type} {product.color_rgba[:6]}".lower()
    return all(word in text for word in query.lower().split())


def _stock_lookup(call: ToolCall, arguments: StockQuery) -> list[ProductSummary]:
    cards = stock.get_inventory(call.caller, call.session)
    return [card for card in cards if _matches(card.product, arguments.query)]


STOCK_LOOKUP = Tool(
    name="stock_lookup",
    description="Find products by name, material or color. Gives each matching product's "
    "ID, spool counts by spool state (sealed, open, empty, unknown) and available grams "
    "(grams of its Sealed and Open spools not held for a print request), as the "
    "inventory read (GET /api/v1/inventory) does.",
    role=Role.VIEWER,
    arguments=StockQuery,
    result=list[ProductSummary],
    run=_stock_lookup,
)
