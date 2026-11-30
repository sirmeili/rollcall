"""Editor and Admin machine tokens move requests and change holds as an Editor or Admin
does, each change recorded under the token's name (ADR-0028). Photos, printing and edits stay
a signed-in person's."""

from typing import Any

import pytest
from api_helpers import CSRF, admin, bearer
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, person, put_in, stock, submitted
from test_machine_tokens import make_token

from rollcall.domain.enums import Role
from rollcall.print_requests.access import EDITORS_NOT_NOW
from rollcall.print_requests.gates import HOLDS_EDITORS_ONLY
from rollcall.print_requests.pipeline import NOT_YOURS_TO_MOVE

BLACK_PLA = "000000FF"


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


def _approve(frank: TestClient, created: dict[str, Any], grams: int) -> dict[str, Any]:
    [choice] = created["choices"]
    response = frank.post(
        f"{REQUESTS}/{created['id']}/moves",
        json={
            "from_status": "submitted",
            "to_status": "approved",
            "grams": {str(choice["id"]): grams},
        },
        headers=CSRF,
    )
    assert response.status_code == 200, response.text
    return response.json()


def _queued(client: TestClient, token: str, sam: TestClient, frank: TestClient) -> dict:
    """A request of sam's for a product in stock, approved by frank, which lands on Queued."""
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    created = submitted(sam, choices=[{"product_id": pla, "note": ""}])
    queued = _approve(frank, created, 100)
    assert queued["status"] == "queued"
    return queued


def _hold(read: dict[str, Any]) -> dict[str, Any]:
    [choice] = read["choices"]
    [hold] = choice["holds"]
    return hold


def _by(entry: dict[str, Any]) -> tuple[str, str | None, str | None]:
    return entry["kind"], entry["username"], entry["token_name"]


# --- Moves ------------------------------------------------------------------------------------


def test_an_editor_token_makes_a_printing_move_under_its_name(
    client: TestClient, token: str, sam: TestClient, frank: TestClient
) -> None:
    queued = _queued(client, token, sam, frank)
    ha = make_token(client, Role.EDITOR, name="Kitchen HA")

    response = client.post(
        f"{REQUESTS}/{queued['id']}/moves",
        json={"from_status": "queued", "to_status": "printing"},
        headers=bearer(ha["token"]),
    )

    assert response.status_code == 200, response.text
    entry = response.json()["history"][0]
    assert (*_by(entry), entry["to_value"]) == ("status_changed", None, "Kitchen HA", "printing")


def test_an_editor_token_is_offered_the_editors_moves_and_not_the_admins(
    client: TestClient, sam: TestClient
) -> None:
    created = submitted(sam)
    ha = make_token(client, Role.EDITOR, name="Kitchen HA")

    read = client.get(f"{REQUESTS}/{created['id']}", headers=bearer(ha["token"])).json()
    response = client.post(
        f"{REQUESTS}/{created['id']}/moves",
        json={"from_status": "submitted", "to_status": "rejected", "note": "No."},
        headers=bearer(ha["token"]),
    )

    assert read["moves"] == []
    assert (response.status_code, response.json()["detail"]) == (403, NOT_YOURS_TO_MOVE)


def test_a_viewer_token_moves_nothing(client: TestClient, sam: TestClient) -> None:
    created = submitted(sam)
    viewer = make_token(client, Role.VIEWER, name="Wall panel")

    response = client.post(
        f"{REQUESTS}/{created['id']}/moves",
        json={"from_status": "submitted", "to_status": "cancelled", "note": "x"},
        headers=bearer(viewer["token"]),
    )

    assert response.status_code == 403


# --- Holds ------------------------------------------------------------------------------------


@pytest.mark.parametrize("role", [Role.EDITOR, Role.ADMIN])
def test_an_editor_or_admin_token_changes_a_queued_requests_holds_under_its_name(
    client: TestClient, token: str, sam: TestClient, frank: TestClient, role: Role
) -> None:
    queued = _queued(client, token, sam, frank)
    hold = _hold(queued)
    agent = make_token(client, role, name="Agent")

    response = client.put(
        f"{REQUESTS}/{queued['id']}/holds/{hold['id']}",
        json={"from_status": "queued", "spool_id": hold["spool_id"], "grams": 60},
        headers=bearer(agent["token"]),
    )

    assert response.status_code == 200, response.text
    read = response.json()
    assert read["can_change_holds"] is True
    assert _hold(read)["grams"] == 60
    assert _by(read["history"][0]) == ("holds_changed", None, "Agent")


def test_an_editor_token_changes_no_holds_while_a_request_is_approved_and_an_admin_token_does(
    client: TestClient, token: str, sam: TestClient, frank: TestClient
) -> None:
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    created = submitted(sam, choices=[{"product_id": pla, "note": ""}])
    [choice] = created["choices"]
    put_in(frank, created["id"], "approved")
    editor = make_token(client, Role.EDITOR, name="Kitchen HA")
    agent = make_token(client, Role.ADMIN, name="Agent")
    path = f"{REQUESTS}/{created['id']}/choices/{choice['id']}/grams"
    body = {"from_status": "approved", "grams": 50}

    by_editor = client.put(path, json=body, headers=bearer(editor["token"]))
    by_admin = client.put(path, json=body, headers=bearer(agent["token"]))

    assert (by_editor.status_code, by_editor.json()["detail"]) == (403, EDITORS_NOT_NOW)
    assert by_admin.status_code == 200, by_admin.text
    # Covered now, so it moved on to Queued by itself after the change.
    automatic, changed = by_admin.json()["history"][:2]
    assert (automatic["to_value"], automatic["automatic"]) == ("queued", True)
    assert _by(changed) == ("holds_changed", None, "Agent")


def test_a_viewer_token_and_the_admin_token_change_no_holds(
    client: TestClient, token: str, sam: TestClient, frank: TestClient
) -> None:
    queued = _queued(client, token, sam, frank)
    hold = _hold(queued)
    viewer = make_token(client, Role.VIEWER, name="Wall panel")
    path = f"{REQUESTS}/{queued['id']}/holds/{hold['id']}?from_status=queued"

    for headers in (bearer(viewer["token"]), admin()):
        response = client.delete(path, headers=headers)
        assert (response.status_code, response.json()["detail"]) == (403, HOLDS_EDITORS_ONLY)
