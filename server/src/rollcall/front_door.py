"""The server as the Rust front door's child (ADR-0034).

The front door (`server-rs/`) listens on the port and does everything. This app only checks the
settings and the database as it starts. The front door asks it, over a private Unix socket,
whether it is alive.

Only the front door starts this app, on a socket nobody else can open, and no client's request
ever gets here.
"""

from fastapi import FastAPI
from starlette.requests import Request
from starlette.responses import JSONResponse

from rollcall import main

ALIVE_PATH = "/front-door/alive"


def create_app() -> FastAPI:
    """The app the front door starts."""
    app = main.create_app()
    app.add_route(ALIVE_PATH, _alive, include_in_schema=False)
    return app


async def _alive(_request: Request) -> JSONResponse:
    """Nothing: that it answers is the news."""
    return JSONResponse({})
