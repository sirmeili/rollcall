"""Every MCP tool, in the order `tools/list` gives them."""

from rollcall.mcp_server.printers import PRINTER_STATUS
from rollcall.mcp_server.stock import STOCK_LOOKUP
from rollcall.mcp_server.tool import Tool

TOOLS: list[Tool] = [STOCK_LOOKUP, PRINTER_STATUS]
