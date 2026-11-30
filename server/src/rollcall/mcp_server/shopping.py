"""Shopping list tools: what to buy and why, as the shopping list read gives it, and adding
spools to it by hand, as the hand-reason add does."""

from pydantic import BaseModel

from rollcall.api import shopping_list
from rollcall.api.shopping_schemas import HandReasonIn, ShoppingListOut
from rollcall.domain.enums import Role
from rollcall.mcp_server.tool import Tool, ToolCall


class NoArguments(BaseModel):
    pass


def _shopping_list(call: ToolCall, arguments: NoArguments) -> ShoppingListOut:
    return shopping_list.read(call.caller, call.session, call.request)


SHOPPING_LIST = Tool(
    name="shopping_list",
    description="The shopping list, as its read (GET /api/v1/shopping-list) gives it: each "
    "product to buy as one shopping list item, with the spools to buy, its reasons (print "
    "requests short of it, low stock, spools added by hand) and the spools on order, "
    "grouped by filament line, then the products not in the catalog.",
    role=Role.VIEWER,
    arguments=NoArguments,
    result=ShoppingListOut,
    run=_shopping_list,
)


def _shopping_list_add(call: ToolCall, arguments: HandReasonIn) -> ShoppingListOut:
    return shopping_list.add_by_hand(arguments, call.caller, call.session, call.request)


SHOPPING_LIST_ADD = Tool(
    name="shopping_list_add",
    description="Add spools to the shopping list by hand, for a product (product_id, from "
    "stock_lookup) or a catalog color (catalog_color, its ID from catalog_search); give one, "
    "not both. A catalog color with no linked product gets a provisional 'From the catalog' "
    "product. Adds to the product's item, as its own reason, by this token. Gives the "
    "shopping list as it now stands, as the hand-reason add "
    "(POST /api/v1/shopping-list/hand-reasons) does.",
    role=Role.EDITOR,
    arguments=HandReasonIn,
    result=ShoppingListOut,
    run=_shopping_list_add,
)
