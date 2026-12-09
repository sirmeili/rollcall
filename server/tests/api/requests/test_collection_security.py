"""Security suite for collections (see docs/testing.md): every collection route refuses no
credentials, scanners, every machine token and the admin token, and cookie writes need the
CSRF header. Collections are for signed-in people only (#414); a Requester's 404 on
another's collection is in test_collections.py."""

from typing import Any

import pytest
from api_helpers import COLLECTION_ROUTES as ROUTES
from api_helpers import CSRF, admin, bearer
from collection_helpers import created
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import queued
from request_helpers import REQUESTS, person, stock
from test_collection_totals import put_job_in
from test_request_cost import BLACK_PLA, printed

from rollcall.domain.enums import Role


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


# The tokens that read requests and print jobs: each reads none of their collections.
READERS = ["Editor machine token", "Admin machine token", "admin token"]


def _reader(client: TestClient, kind: str) -> dict[str, str]:
    if kind == "admin token":
        return admin()
    role = Role.ADMIN if kind == "Admin machine token" else Role.EDITOR
    made = client.post("/api/v1/tokens", json={"name": "Script", "role": role}, headers=admin())
    return bearer(made.json()["token"])


def _put_in(frank: TestClient, request_id: int, collection_id: int | None) -> None:
    response = frank.put(
        f"{REQUESTS}/{request_id}/collection", json={"collection_id": collection_id}, headers=CSRF
    )
    assert response.status_code == 200, response.text


@pytest.mark.parametrize("kind", READERS)
def test_tokens_read_no_collection_on_a_request(
    app: FastAPI, client: TestClient, token: str, kind: str
) -> None:
    frank = person(app, "frank", Role.ADMIN)
    sam = person(app, "sam")
    request_id = queued(sam, frank, stock(client, token, BLACK_PLA, "PLA", "received"))
    holders = created(frank, "Sensor holders")["id"]
    gifts = created(frank, "Gifts")["id"]
    for collection_id in (holders, gifts, None):
        _put_in(frank, request_id, collection_id)
    _put_in(frank, request_id, holders)

    shown = client.get(f"{REQUESTS}/{request_id}", headers=_reader(client, kind)).json()

    assert shown["collection"] is None
    assert shown["can_change_collection"] is False
    entries = [e for e in shown["history"] if e["kind"].startswith("collection_")]
    assert len(entries) == 4
    assert {(e["from_collection"], e["to_collection"]) for e in entries} == {(None, None)}


@pytest.mark.parametrize("kind", READERS)
def test_tokens_read_no_collection_on_a_print_job(
    app: FastAPI, client: TestClient, kind: str
) -> None:
    frank = person(app, "frank", Role.ADMIN)
    holders = created(frank, "Sensor holders")["id"]
    job = printed(app, [])
    put_job_in(frank, holders, job)
    assert [j["collection"] for j in frank.get("/api/v1/print-jobs").json()] == [
        {"id": holders, "name": "Sensor holders", "owner": "frank"}
    ]

    listed = client.get("/api/v1/print-jobs", headers=_reader(client, kind)).json()

    assert [(j["id"], j["collection"]) for j in listed] == [(job, None)]
