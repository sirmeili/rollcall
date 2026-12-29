"""The server as the Rust front door's child (ADR-0034).

The front door (`server-rs/`) listens on the port and forwards each request over a private Unix
socket, where uvicorn can't see who the client is. The front door says so in a header of its
own, `X-RollCall-Peer: <address> <port>`, after removing any the client sent. This module puts
that address back where uvicorn puts a TCP client's, so everything after it, the LAN check in
`net.py` included, works as it does without the front door.

Only the front door starts this app, on a socket nobody else can open. `rollcall.main:create_app`,
which listens on a port in development, never reads the header.
"""

import os
from ipaddress import ip_address

from starlette.types import ASGIApp, Receive, Scope, Send
from uvicorn.middleware.proxy_headers import ProxyHeadersMiddleware

from rollcall import main

PEER_HEADER = b"x-rollcall-peer"
# uvicorn's own default for FORWARDED_ALLOW_IPS.
UVICORN_TRUSTED_PROXIES = "127.0.0.1,::1"


def create_app() -> ASGIApp:
    """The app the front door starts, with uvicorn's `--no-proxy-headers`."""
    return behind_front_door(main.create_app())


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
