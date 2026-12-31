"""Helpers for print request tests: Requesters, stock on the shelf, and request bodies."""

from datetime import date, timedelta
from pathlib import Path
from typing import Any

from api_helpers import CSRF, browser, login, make_user
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from stock_helpers import Roll, scan

from rollcall.db.request_models import PrintRequest
from rollcall.domain.enums import RequestStatus, Role

REQUESTS = "/api/v1/requests"
UPLOADS = f"{REQUESTS}/uploads"
# Catalog colors in the faked OFDB export.
BLACK = "var-black"
JADE_WHITE = "var-jade"
# The owner's real 3MF files.
FIXTURES = Path(__file__).parents[2] / "print_requests" / "fixtures" / "3mf"


def app_today(app: FastAPI, days: int = 0) -> date:
    """Today as the server's clock gives it, in the app's time zone, moved by `days`: the day
    needed-by dates are judged against. Never the machine's own date, which differs from it
    for part of each day."""
    return app.state.print_requests.clock.today() + timedelta(days=days)


def fixture(name: str) -> bytes:
    return (FIXTURES / name).read_bytes()


def uploaded(user: TestClient, content: bytes, name: str = "model.3mf") -> dict[str, Any]:
    """A checked upload, as its response gives it."""
    response = user.post(
        UPLOADS,
        params={"name": name},
        content=content,
        headers={**CSRF, "Content-Type": "application/octet-stream"},
    )
    assert response.status_code == 201, response.text
    return response.json()


def person(
    app: FastAPI, username: str, role: Role = Role.VIEWER, *, requester: bool = True
) -> TestClient:
    """A browser signed in as a new user."""
    make_user(app, username, role, requester=requester)
    user = browser(app)
    login(user, username)
    return user


def stock(client: TestClient, token: str, rgba: str, material: str, *actions: str) -> int:
    """One spool of a product, scanned through `actions`; the product's ID."""
    tag = Roll(
        color_rgba=rgba,
        filament_type=material,
        detailed_filament_type=material,
        material_id=f"GF{material[:3]}",
        variant_id=f"{material[:3]}-{rgba[:2]}",
    )
    result: dict[str, Any] = {}
    for action in actions:
        result = scan(client, token, tag, action)
    return result["product"]["id"]


def request_body(**overrides: Any) -> dict[str, Any]:
    body: dict[str, Any] = {
        "title": "Lithophane lamp shade",
        "notes": "",
        "quantity": 1,
        "needed_by": None,
        "priority": "normal",
        "link": "https://makerworld.com/en/models/412877",
        "choices": [{"catalog_color": JADE_WHITE, "note": ""}],
    }
    body.update(overrides)
    return body


def submit(user: TestClient, **overrides: Any) -> Response:
    return user.post(REQUESTS, json=request_body(**overrides), headers=CSRF)


def submitted(user: TestClient, **overrides: Any) -> dict[str, Any]:
    response = submit(user, **overrides)
    assert response.status_code == 201, response.text
    return response.json()


def approve_body(request: dict[str, Any], grams: int = 10, note: str = "") -> dict[str, Any]:
    """Approve, with the same grams for every filament choice."""
    return {
        "from_status": "submitted",
        "to_status": "approved",
        "note": note,
        "grams": {str(choice["id"]): grams for choice in request["choices"]},
    }


def approve(user: TestClient, request: dict[str, Any], grams: int = 10, note: str = "") -> Response:
    """Approve with `grams` for every choice. With nothing in stock, it lands on Waiting on
    Filament."""
    return user.post(
        f"{REQUESTS}/{request['id']}/moves", json=approve_body(request, grams, note), headers=CSRF
    )


def move(
    user: TestClient, request_id: int, from_status: str, to_status: str, note: str = ""
) -> Response:
    """Move the request; Approve and Reprint give 10 g for every choice the user can see.
    With nothing in stock, Reprint lands on Waiting on Filament."""
    body: dict[str, Any] = {"from_status": from_status, "to_status": to_status, "note": note}
    if to_status == "approved" or (from_status, to_status) == ("failed", "queued"):
        choices = user.get(f"{REQUESTS}/{request_id}").json().get("choices", [])
        body["grams"] = {str(choice["id"]): 10 for choice in choices}
    return user.post(f"{REQUESTS}/{request_id}/moves", json=body, headers=CSRF)


def printing(sam: TestClient, frank: TestClient) -> int:
    """A request of sam's, moved on to Printing."""
    request_id = submitted(sam)["id"]
    at = "submitted"
    for to_status in ("approved", "queued", "printing"):
        response = move(frank, request_id, at, to_status)
        assert response.status_code == 200
        at = response.json()["status"]
    return request_id


def put_in(user: TestClient, request_id: int, status: str) -> None:
    """Put the request in `status` straight, as for Approved, which a request now passes
    through within Approve."""
    with user.app.state.session_factory() as session:  # type: ignore[attr-defined]
        session.get(PrintRequest, request_id).status = RequestStatus(status)
        session.commit()
