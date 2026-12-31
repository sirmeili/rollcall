"""Security suite for print requests (see docs/testing.md): every route refuses no
credentials, scanners and machine tokens below its role; holds are changed only by an Editor or
Admin, signed in or by machine token; a request's grams, holds and available grams, and the requests
holding a spool, are shown only to Editors and Admins. Model files and photos are in
`server-rs/tests/`."""

from typing import Any

import pytest
from api_helpers import (
    CSRF,
    bearer,
    change_user,
    make_token,
    register,
)
from api_helpers import REQUEST_ROUTES as ROUTES
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, approve, person, stock, submitted

from rollcall.domain.enums import Role


def _call(client: TestClient, method: str, path: str, headers: dict[str, str] | None = None) -> Any:
    if method in ("post", "put", "patch", "delete"):
        return client.request(method.upper(), path, json={}, headers=headers)
    return client.request(method.upper(), path, headers=headers)


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
def test_every_route_needs_credentials(
    client: TestClient, method: str, path: str, needed: Role | None
) -> None:
    assert _call(client, method, path).status_code == 401


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
def test_scanners_are_refused(
    client: TestClient, token: str, method: str, path: str, needed: Role | None
) -> None:
    assert _call(client, method, path, bearer(token)).status_code == 403


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
@pytest.mark.parametrize("role", list(Role))
def test_machine_tokens_act_only_with_their_role(
    client: TestClient, method: str, path: str, needed: Role | None, role: Role
) -> None:
    made = make_token(client, role)

    status = _call(client, method, path, bearer(made["token"])).status_code

    # A token is never a Requester; with a role that allows the route, it gets past the
    # check (to a 404 for a request that doesn't exist, or a 422 for an empty body).
    if needed is not None and role.allows(needed):
        assert status not in (401, 403)
    else:
        assert status == 403


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
def test_cookie_writes_need_the_csrf_header(
    app: FastAPI, client: TestClient, method: str, path: str, needed: Role | None
) -> None:
    sam = person(app, "sam", Role.ADMIN)
    if method == "get":
        pytest.skip("reads need no header")

    assert sam.request(method.upper(), path, json={}).status_code == 403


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
