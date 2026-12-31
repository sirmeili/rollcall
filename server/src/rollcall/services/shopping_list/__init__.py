"""The shopping list: one item per product that needs buying, with the reasons it is there.
Each item's need is worked out live every time the list is read; nothing about it is stored
(ADR-0021)."""

from rollcall.services.shopping_list.catalog_products import product_for_color
from rollcall.services.shopping_list.hand import add_by_hand
from rollcall.services.shopping_list.needs import RequestNeedsReader, RequestShort
from rollcall.services.shopping_list.on_order import on_order_by_product
from rollcall.services.shopping_list.read import (
    HandAdded,
    Line,
    LowStock,
    Reason,
    ShoppingList,
    ShoppingListItem,
    read,
)
from rollcall.services.shopping_list.shopping_history import ShoppingHistoryEntry
from rollcall.services.shopping_list.size import ItemSize, SizeFrom
from rollcall.services.shopping_list.stage import ItemStage, Stage, stages
from rollcall.services.shopping_list.suggestions import (
    OpenSuggestion,
    open_suggestions,
)

__all__ = [
    "HandAdded",
    "ItemSize",
    "ItemStage",
    "Line",
    "LowStock",
    "OpenSuggestion",
    "Reason",
    "RequestNeedsReader",
    "RequestShort",
    "ShoppingList",
    "ShoppingHistoryEntry",
    "ShoppingListItem",
    "SizeFrom",
    "Stage",
    "add_by_hand",
    "on_order_by_product",
    "open_suggestions",
    "product_for_color",
    "read",
    "stages",
]
