"""Shopping list tools: adding spools to the list by hand, as the hand-reason add does."""

from rollcall.api import shopping_list
from rollcall.api.shopping_schemas import HandReasonIn, ShoppingListOut
from rollcall.domain.enums import Role
from rollcall.mcp_server.tool import Tool, ToolCall


def _shopping_list_add(call: ToolCall, arguments: HandReasonIn) -> ShoppingListOut:
    return shopping_list.add_by_hand(arguments, call.caller, call.session, call.request)


SHOPPING_LIST_ADD = Tool(
    name="shopping_list_add",
    description="Add spools to the shopping list by hand, for a product (product_id, from "
    "stock_lookup) or a catalog color (catalog_color, its ID); give one, not both. A catalog "
    "color with no linked product gets a provisional 'From the catalog' product. Adds to the "
    "product's item, as its own reason, by this token. Gives the shopping list as it now "
    "stands, as the hand-reason add (POST /api/v1/shopping-list/hand-reasons) does.",
    role=Role.EDITOR,
    arguments=HandReasonIn,
    result=ShoppingListOut,
    run=_shopping_list_add,
)
