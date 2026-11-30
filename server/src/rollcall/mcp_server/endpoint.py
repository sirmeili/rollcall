"""/mcp: stateless Streamable HTTP, answered only for a machine token (ADR-0027), and only
from TRUSTED_NETWORKS like every bearer token (ADR-0006)."""

from collections.abc import AsyncIterator
from contextlib import asynccontextmanager

import anyio
from fastapi import HTTPException
from mcp.server.streamable_http_manager import StreamableHTTPSessionManager
from starlette.requests import Request
from starlette.responses import JSONResponse
from starlette.types import Receive, Scope, Send

from rollcall.auth import Principal, require_machine_token
from rollcall.mcp_server.server import CALLER, mcp_server

MCP_PATH = "/mcp"


def _caller(request: Request) -> Principal:
    with request.app.state.session_factory() as session:
        return require_machine_token(request, session)


class McpEndpoint:
    """An ASGI app for the route at MCP_PATH; it answers while `running()`."""

    def __init__(self) -> None:
        self._server = mcp_server()
        self._manager: StreamableHTTPSessionManager | None = None

    @asynccontextmanager
    async def running(self) -> AsyncIterator[None]:
        """Serve /mcp for the app's lifespan. No server sessions: each request stands alone."""
        manager = StreamableHTTPSessionManager(app=self._server, stateless=True, json_response=True)
        async with manager.run():
            self._manager = manager
            try:
                yield
            finally:
                self._manager = None

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        assert self._manager is not None  # noqa: S101 - the app's lifespan runs it
        request = Request(scope)
        try:
            caller = await anyio.to_thread.run_sync(_caller, request)
        except HTTPException as refused:
            response = JSONResponse(
                {"detail": refused.detail}, refused.status_code, headers=refused.headers
            )
            await response(scope, receive, send)
            return
        setattr(request.state, CALLER, caller)
        await self._manager.handle_request(scope, receive, send)
