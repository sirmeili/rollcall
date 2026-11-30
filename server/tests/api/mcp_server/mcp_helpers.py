"""Helpers for MCP tests: machine tokens, and JSON-RPC sent to /mcp over HTTP."""

from itertools import count
from typing import Any

from api_helpers import admin, bearer
from fastapi.testclient import TestClient
from httpx import Response

from rollcall.domain.enums import Role

MCP = "/mcp"
# What a Streamable HTTP client sends with every POST.
ACCEPT = {"Accept": "application/json, text/event-stream"}

_ids = count(1)


def machine_token(client: TestClient, role: Role = Role.VIEWER, name: str = "Claude Code") -> str:
    """A new machine token with `role`, made with the admin token."""
    response = client.post(
        "/api/v1/tokens", json={"name": name, "role": role.value}, headers=admin()
    )
    assert response.status_code == 201, response.text
    return response.json()["token"]


def post_rpc(
    client: TestClient,
    method: str,
    params: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
) -> Response:
    """One JSON-RPC request to /mcp, as an MCP client sends it."""
    body: dict[str, Any] = {"jsonrpc": "2.0", "id": next(_ids), "method": method}
    if params is not None:
        body["params"] = params
    return client.post(MCP, json=body, headers={**ACCEPT, **(headers or {})})


def rpc(client: TestClient, token: str, method: str, params: dict[str, Any] | None = None) -> Any:
    """The result of a JSON-RPC request made with `token`; fails on an HTTP or JSON-RPC error."""
    response = post_rpc(client, method, params, bearer(token))
    assert response.status_code == 200, response.text
    message = response.json()
    assert "error" not in message, message
    return message["result"]


def tool_names(client: TestClient, token: str) -> list[str]:
    return [tool["name"] for tool in rpc(client, token, "tools/list")["tools"]]


def call_tool(client: TestClient, token: str, name: str, arguments: dict[str, Any]) -> Any:
    """The structured result of a tool call that succeeded."""
    result = rpc(client, token, "tools/call", {"name": name, "arguments": arguments})
    assert not result.get("isError"), result
    return result["structuredContent"]["result"]


def tool_error(client: TestClient, token: str, name: str, arguments: dict[str, Any]) -> str:
    """The message of a tool call that ended in a tool error (not a protocol error)."""
    result = rpc(client, token, "tools/call", {"name": name, "arguments": arguments})
    assert result["isError"] is True, result
    [content] = result["content"]
    return content["text"]
