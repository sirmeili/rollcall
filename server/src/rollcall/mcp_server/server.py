"""The MCP server: lists the tools a machine token's role allows, and runs them.

A refusal REST answers with a problem (a validation error, 403, 404, or a Print Requests
refusal) comes back as a tool error carrying the same message, not as a protocol error
(ADR-0027).
"""

import json
from typing import Any

import anyio
import mcp_types as types
from fastapi import HTTPException
from mcp.server import Server
from mcp.server.context import ServerRequestContext
from pydantic import ValidationError
from starlette.requests import Request

from rollcall.api.errors import problem
from rollcall.api.requests import refusal_detail
from rollcall.auth import Principal
from rollcall.mcp_server import tools
from rollcall.mcp_server.tool import Tool, ToolCall
from rollcall.print_requests.interface import Refused
from rollcall.version import server_version

# Where the endpoint leaves the machine token's caller, on the request's state.
CALLER = "mcp_caller"


def _request(ctx: ServerRequestContext[Any, Any]) -> Request:
    request = ctx.request
    assert isinstance(request, Request)  # noqa: S101 - /mcp is only served over HTTP
    return request


def _caller(request: Request) -> Principal:
    return getattr(request.state, CALLER)


def _offered(caller: Principal) -> list[Tool]:
    return [tool for tool in tools.TOOLS if tool.allows(caller)]


def _error(message: Any) -> types.CallToolResult:
    text = message if isinstance(message, str) else json.dumps(message)
    return types.CallToolResult(content=[types.TextContent(text=text)], is_error=True)


def _run(tool: Tool, request: Request, arguments: dict[str, Any]) -> types.CallToolResult:
    try:
        parsed = tool.arguments.model_validate(arguments)
    except ValidationError as invalid:
        # As the API's 422: where each problem is and what is wrong, never what was sent.
        return _error([problem(error) for error in invalid.errors()])
    with request.app.state.session_factory() as session:
        call = ToolCall(caller=_caller(request), session=session, request=request)
        try:
            structured = tool.structured(tool.run(call, parsed))
        except HTTPException as refused:
            return _error(refused.detail)
        except Refused as refused:
            return _error(refusal_detail(refused))
    text = json.dumps(structured["result"])
    return types.CallToolResult(
        content=[types.TextContent(text=text)], structured_content=structured
    )


async def _list_tools(
    ctx: ServerRequestContext[Any, Any], params: types.PaginatedRequestParams | None
) -> types.ListToolsResult:
    offered = _offered(_caller(_request(ctx)))
    return types.ListToolsResult(tools=[tool.definition() for tool in offered])


async def _call_tool(
    ctx: ServerRequestContext[Any, Any], params: types.CallToolRequestParams
) -> types.CallToolResult:
    request = _request(ctx)
    tool = next((tool for tool in tools.TOOLS if tool.name == params.name), None)
    if tool is None:
        return _error(f"no tool named {params.name}")
    if not tool.allows(_caller(request)):
        return _error(f"requires the {tool.role.value} role")
    # The services are synchronous, as in the REST routes, so they run off the event loop.
    return await anyio.to_thread.run_sync(_run, tool, request, params.arguments or {})


def mcp_server() -> Server:
    return Server(
        "RollCall",
        version=server_version(),
        on_list_tools=_list_tools,
        on_call_tool=_call_tool,
    )
