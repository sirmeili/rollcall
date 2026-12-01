"""Every MCP tool, in the order `tools/list` gives them."""

from rollcall.mcp_server.catalog import CATALOG_SEARCH
from rollcall.mcp_server.printers import PRINTER_STATUS
from rollcall.mcp_server.request_check import CHECK_REQUEST
from rollcall.mcp_server.requests import (
    HOLD_ADD,
    HOLD_RELEASE,
    HOLD_SET,
    REQUEST_GET,
    REQUEST_LIST,
    REQUEST_SET_STATUS,
)
from rollcall.mcp_server.shopping import SHOPPING_LIST, SHOPPING_LIST_ADD
from rollcall.mcp_server.stock import STOCK_LOOKUP
from rollcall.mcp_server.tool import Tool

TOOLS: list[Tool] = [
    STOCK_LOOKUP,
    CATALOG_SEARCH,
    REQUEST_LIST,
    REQUEST_GET,
    CHECK_REQUEST,
    SHOPPING_LIST,
    SHOPPING_LIST_ADD,
    PRINTER_STATUS,
    REQUEST_SET_STATUS,
    HOLD_ADD,
    HOLD_SET,
    HOLD_RELEASE,
]
