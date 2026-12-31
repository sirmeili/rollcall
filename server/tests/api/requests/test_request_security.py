"""Security suite for print requests (see docs/testing.md), as far as the MCP tools read them:
another user's request reads as not found; a request's grams, holds and available grams are shown
only to Editors and Admins. Every route of print requests is the Rust front door's, and its tests
are in `server-rs/tests/`."""

import pytest
from api_helpers import (
    CSRF,
    change_user,
    register,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, approve, person, stock, submitted

from rollcall.domain.enums import Role


def test_another_users_request_reads_as_not_found_on_every_route(
    app: FastAPI, client: TestClient
) -> None:
    theirs = submitted(person(app, "maya"))["id"]
    sam = person(app, "sam")

    assert sam.get(f"{REQUESTS}/{theirs}").status_code == 404
    moved = sam.post(
        f"{REQUESTS}/{theirs}/moves",
        json={"from_status": "submitted", "to_status": "approved"},
        headers=CSRF,
    )
    assert moved.status_code == 404


# --- Holds --------------------------------------------------------------------------------

STAFF_ONLY = ("grams", "short_g", "holds", "available_g")


def test_a_requester_and_a_viewer_get_no_grams_shortfall_holds_or_available_grams(
    app: FastAPI, client: TestClient, token: str
) -> None:
    pla = stock(client, token, "000000FF", "PLA", "received")
    sam = person(app, "sam")
    vic = person(app, "vic")
    frank = person(app, "frank", Role.ADMIN, requester=False)
    choices = [{"product_id": pla, "note": ""}]
    sams, vics = submitted(sam, choices=choices), submitted(vic, choices=choices)
    for request in (sams, vics):
        assert approve(frank, request, grams=100).status_code == 200
    # Vic is a Viewer who no longer holds Requester, and still sees their own request.
    change_user(vic, requester=False)

    for user, request in ((sam, sams), (vic, vics)):
        [shown] = user.get(f"{REQUESTS}/{request['id']}").json()["choices"]
        assert {field: shown[field] for field in STAFF_ONLY} == dict.fromkeys(STAFF_ONLY)
        assert shown["held"] is True
    [staff] = frank.get(f"{REQUESTS}/{sams['id']}").json()["choices"]
    assert all(staff[field] is not None for field in STAFF_ONLY)


@pytest.fixture
def token(client: TestClient) -> str:
    return register(client)
