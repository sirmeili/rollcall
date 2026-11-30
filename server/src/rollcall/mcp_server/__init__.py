"""The MCP server at /mcp, for agents with a machine token (ADR-0027).

Each tool wraps one REST route in process: it calls what the route calls, returns the
route's response model and is listed to a token only when the token's role may use that
route. MCP has no permissions or rules of its own.

To add a tool, write a `Tool` beside its area's others (`stock.py` for stock) and add it to
`TOOLS` in `tools.py`.
"""
