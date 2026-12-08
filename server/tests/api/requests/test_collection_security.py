"""Security suite for collections (see docs/testing.md): every collection route refuses no
credentials, scanners, every machine token and the admin token, and cookie writes need the
CSRF header. Collections are for signed-in people only (#414); a Requester's 404 on
another's collection is in test_collections.py."""

from typing import Any

import pytest
from api_helpers import admin, bearer
from collection_helpers import COLLECTIONS
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import person

from rollcall.domain.enums import Role

ROUTES = [
    ("get", COLLECTIONS),
    ("post", COLLECTIONS),
    ("get", f"{COLLECTIONS}/1"),
    ("patch", f"{COLLECTIONS}/1"),
    ("put", f"{COLLECTIONS}/1/owner"),
    ("delete", f"{COLLECTIONS}/1"),
]


def _call(client: TestClient, method: str, path: str, headers: dict[str, str] | None = None) -> Any:
    if method in ("post", "put", "patch"):
        return client.request(method.upper(), path, json={}, headers=headers)
    return client.request(method.upper(), path, headers=headers)


@pytest.mark.parametrize(("method", "path"), ROUTES)
def test_every_route_needs_credentials(client: TestClient, method: str, path: str) -> None:
    assert _call(client, method, path).status_code == 401


@pytest.mark.parametrize(("method", "path"), ROUTES)
def test_scanners_are_refused(client: TestClient, token: str, method: str, path: str) -> None:
    assert _call(client, method, path, bearer(token)).status_code == 403


@pytest.mark.parametrize(("method", "path"), ROUTES)
@pytest.mark.parametrize("role", list(Role))
def test_machine_tokens_of_every_role_are_refused(
    client: TestClient, method: str, path: str, role: Role
) -> None:
    made = client.post("/api/v1/tokens", json={"name": "Script", "role": role}, headers=admin())

    assert _call(client, method, path, bearer(made.json()["token"])).status_code == 403


@pytest.mark.parametrize(("method", "path"), ROUTES)
def test_the_admin_token_is_refused(client: TestClient, method: str, path: str) -> None:
    assert _call(client, method, path, admin()).status_code == 403


@pytest.mark.parametrize(("method", "path"), ROUTES)
def test_cookie_writes_need_the_csrf_header(
    app: FastAPI, client: TestClient, method: str, path: str
) -> None:
    sam = person(app, "sam", Role.ADMIN)
    if method == "get":
        pytest.skip("reads need no header")

    assert sam.request(method.upper(), path, json={}).status_code == 403
