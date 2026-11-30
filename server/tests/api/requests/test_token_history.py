"""Request history entries made with a machine token record the token, and the request read
names it, even once it is revoked (#341). Automatic moves keep their own label."""

from typing import Any

import pytest
from api_helpers import CSRF, admin, bearer
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, approve_body, person, submitted
from sqlalchemy.orm import Session
from test_machine_tokens import make_token

from rollcall.db.request_models import RequestHistory
from rollcall.domain.enums import HistoryKind, Role


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def agent(client: TestClient) -> dict:
    return make_token(client, Role.ADMIN, name="Agent")


def _history(client: TestClient, request_id: int) -> list[dict[str, Any]]:
    """Newest first."""
    return client.get(f"{REQUESTS}/{request_id}", headers=admin()).json()["history"]


def _by(entry: dict[str, Any]) -> tuple[str | None, str | None]:
    return entry["username"], entry["token_name"]


def test_a_move_with_a_token_is_by_the_token_and_the_automatic_move_after_it_is_not(
    client: TestClient, sam: TestClient, agent: dict
) -> None:
    created = submitted(sam)

    response = client.post(
        f"{REQUESTS}/{created['id']}/moves",
        json=approve_body(created),
        headers=bearer(agent["token"]),
    )

    assert response.status_code == 200, response.text
    automatic, approved, submitted_entry = _history(client, created["id"])
    assert (approved["to_value"], *_by(approved)) == ("approved", None, "Agent")
    assert (automatic["automatic"], *_by(automatic)) == (True, None, None)
    assert _by(submitted_entry) == ("sam", None)


def test_a_priority_change_with_a_token_is_by_the_token(
    client: TestClient, sam: TestClient
) -> None:
    created = submitted(sam)
    ha = make_token(client, Role.EDITOR, name="Kitchen HA")

    response = client.post(
        f"{REQUESTS}/{created['id']}/priority",
        json={"priority": "urgent"},
        headers=bearer(ha["token"]),
    )

    assert response.status_code == 200, response.text
    [changed, _] = response.json()["history"]
    assert (changed["kind"], *_by(changed)) == ("priority_changed", None, "Kitchen HA")


def test_the_token_name_still_shows_once_the_token_is_revoked(
    client: TestClient, sam: TestClient, agent: dict
) -> None:
    created = submitted(sam)
    client.post(
        f"{REQUESTS}/{created['id']}/moves",
        json=approve_body(created),
        headers=bearer(agent["token"]),
    )

    assert client.delete(f"/api/v1/tokens/{agent['id']}", headers=admin()).status_code == 204

    assert _by(_history(client, created["id"])[1]) == (None, "Agent")


def test_an_entry_a_token_made_before_tokens_were_recorded_is_by_a_token(
    client: TestClient, db: Session, sam: TestClient
) -> None:
    created = submitted(sam)
    # As stored before #341: not automatic, with no user and no token.
    db.add(RequestHistory(request_id=created["id"], kind=HistoryKind.PRIORITY_CHANGED))
    db.commit()

    entry = _history(client, created["id"])[0]

    assert _by(entry) == (None, "a token")


def test_the_admin_tokens_move_is_by_a_token(client: TestClient, sam: TestClient) -> None:
    created = submitted(sam)

    client.post(f"{REQUESTS}/{created['id']}/moves", json=approve_body(created), headers=admin())

    assert _by(_history(client, created["id"])[1]) == (None, "a token")


def test_a_persons_entries_are_unchanged(app: FastAPI, client: TestClient, sam: TestClient) -> None:
    created = submitted(sam)
    frank = person(app, "frank", Role.ADMIN, requester=False)

    frank.post(f"{REQUESTS}/{created['id']}/moves", json=approve_body(created), headers=CSRF)

    assert _by(_history(client, created["id"])[1]) == ("frank", None)
