"""The server as the Rust front door's child (ADR-0034).

The front door (`server-rs/`) listens on the port and answers every request. This app makes the
nightly backups. The front door asks it, over a private Unix socket, whether it is alive, for the
health check, and when its last emails were sent, for the Settings page.

Only the front door starts this app, on a socket nobody else can open, and no client's request
ever gets here.
"""

from datetime import datetime

from fastapi import FastAPI
from starlette.requests import Request
from starlette.responses import JSONResponse

from rollcall import main

ALIVE_PATH = "/front-door/alive"
EMAIL_PATH = "/front-door/email"


def create_app() -> FastAPI:
    """The app the front door starts."""
    app = main.create_app()
    app.add_route(ALIVE_PATH, _alive, include_in_schema=False)
    app.add_route(EMAIL_PATH, _email, include_in_schema=False)
    return app


async def _alive(_request: Request) -> JSONResponse:
    """Nothing: that it answers is the news."""
    return JSONResponse({})


async def _email(request: Request) -> JSONResponse:
    """When an email of this app's last went well, and when one last didn't."""
    mail = request.app.state.mail
    success, failure = mail.last_success, mail.last_failure
    return JSONResponse(
        {
            "last_success": _shown(success) if success else None,
            "last_failure": {"at": _shown(failure.at), "message": failure.message}
            if failure
            else None,
        }
    )


def _shown(time: datetime) -> str:
    return time.isoformat().replace("+00:00", "Z")
