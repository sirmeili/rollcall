"""Shopping list tools: what to buy and why, as the shopping list read gives it."""

from pydantic import BaseModel

from rollcall.api import shopping_list
from rollcall.api.shopping_schemas import ShoppingListOut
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
