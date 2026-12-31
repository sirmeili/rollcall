"""The server as the Rust front door's child (ADR-0034).

The front door (`server-rs/`) listens on the port and forwards each request over a private Unix
socket, where uvicorn can't see who the client is. The front door says so in a header of its
own, `X-RollCall-Peer: <address> <port>`, after removing any the client sent. This module puts
that address back where uvicorn puts a TCP client's, so everything after it, the LAN check in
`net.py` included, works as it does without the front door.

The front door answers the health check and the email status itself. For those it asks this app,
at the paths in `_ANSWERS`, for the state of the Home Assistant links and for when this app's
last emails were sent. It does so without the header, so a request with one, which is a
client's, never gets those answers.

Only the front door starts this app, on a socket nobody else can open. `rollcall.main:create_app`,
which listens on a port in development, never reads the header.
"""

import os
from collections.abc import Callable
from datetime import datetime
from ipaddress import ip_address
from typing import Any

from fastapi import FastAPI
from starlette.responses import JSONResponse
from starlette.types import ASGIApp, Receive, Scope, Send
from uvicorn.middleware.proxy_headers import ProxyHeadersMiddleware

from rollcall import main

PEER_HEADER = b"x-rollcall-peer"
HOME_ASSISTANT_PATH = "/front-door/home-assistant"
EMAIL_PATH = "/front-door/email"
# uvicorn's own default for FORWARDED_ALLOW_IPS.
UVICORN_TRUSTED_PROXIES = "127.0.0.1,::1"


def create_app() -> ASGIApp:
    """The app the front door starts, with uvicorn's `--no-proxy-headers`."""
    app = main.create_app()
    return FrontDoorAnswers(behind_front_door(app), app)


def behind_front_door(app: ASGIApp) -> ASGIApp:
    """`app`, seeing the client's address. uvicorn reads the proxy headers before it calls the
    app, when the address isn't known yet, so its proxy handling is applied here instead."""
    trusted = os.environ.get("FORWARDED_ALLOW_IPS", UVICORN_TRUSTED_PROXIES)
    return PeerMiddleware(ProxyHeadersMiddleware(app, trusted_hosts=trusted))  # type: ignore[arg-type]


class PeerMiddleware:
    def __init__(self, app: ASGIApp) -> None:
        self.app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] != "lifespan":
            peers = [value for name, value in scope["headers"] if name == PEER_HEADER]
            # The scope is changed in place, not copied, because uvicorn's access log reads it.
            scope["headers"] = [h for h in scope["headers"] if h[0] != PEER_HEADER]
            scope["client"] = _address(peers)
            # The socket's path, which must not end up in a URL.
            scope["server"] = None
        await self.app(scope, receive, send)


def _home_assistant(app: FastAPI) -> dict[str, Any]:
    """The state of the links: MQTT (off, connecting, connected or disconnected) and events
    (off, ready or failing)."""
    link = app.state.home_assistant
    publisher, sender = link.publisher, link.sender
    return {
        "mqtt": publisher.status.value if publisher is not None else "off",
        "events": sender.status.value if sender is not None else "off",
    }


def _email(app: FastAPI) -> dict[str, Any]:
    """When an email of this app's last went well, and when one last didn't."""
    success, failure = app.state.mail.last_success, app.state.mail.last_failure
    return {
        "last_success": _shown(success) if success else None,
        "last_failure": {"at": _shown(failure.at), "message": failure.message} if failure else None,
    }


def _shown(time: datetime) -> str:
    return time.isoformat().replace("+00:00", "Z")


_ANSWERS: dict[str, Callable[[FastAPI], dict[str, Any]]] = {
    HOME_ASSISTANT_PATH: _home_assistant,
    EMAIL_PATH: _email,
}


class FrontDoorAnswers:
    """`app`, but answering what the front door itself asks."""

    def __init__(self, app: ASGIApp, rollcall: FastAPI) -> None:
        self.app = app
        self.rollcall = rollcall

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        answer = _ANSWERS.get(scope["path"]) if scope["type"] == "http" else None
        if answer is None or _names_a_peer(scope):
            await self.app(scope, receive, send)
            return
        await JSONResponse(answer(self.rollcall))(scope, receive, send)


def _names_a_peer(scope: Scope) -> bool:
    return any(name == PEER_HEADER for name, _ in scope["headers"])


def _address(peers: list[bytes]) -> tuple[str, int] | None:
    """The client's address and port, or None, which is never on the LAN, unless the front door
    gave exactly one."""
    if len(peers) != 1:
        return None
    try:
        host, port = peers[0].decode("ascii").split()
        return str(ip_address(host)), int(port)
    except ValueError:
        return None
