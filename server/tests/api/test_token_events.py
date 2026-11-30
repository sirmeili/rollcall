"""Spool events made with a machine token record the token, with the source Machine token,
and show the token's name, even once it is revoked (#340)."""

import pytest
from api_helpers import CSRF, admin, bearer, scan, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from test_machine_tokens import make_token

from rollcall.db.models import Event
from rollcall.db.types import utcnow
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import EventSource, EventType, Role


@pytest.fixture
def ha(client: TestClient) -> dict:
    return make_token(client, Role.EDITOR, name="Kitchen HA")


@pytest.fixture
def spool_id(client: TestClient, token: str) -> int:
    return scan(client, token, SyntheticTag(), "received")["spool"]["id"]


def _newest_event(client: TestClient) -> dict:
    return client.get("/api/v1/events", headers=admin()).json()["items"][0]


def test_a_manual_action_with_a_token_records_the_token(
    client: TestClient, ha: dict, spool_id: int
) -> None:
    response = client.post(
        f"/api/v1/spools/{spool_id}/events", json={"action": "opened"}, headers=bearer(ha["token"])
    )

    assert response.status_code == 200, response.text
    event = response.json()["event"]
    assert event["source"] == "machine_token"
    assert event["token_name"] == ha["name"]
    assert event["username"] is None
    assert _newest_event(client) == event


def test_a_spool_added_by_hand_with_a_token_records_the_token(
    client: TestClient, ha: dict, spool_id: int
) -> None:
    product_id = client.get(f"/api/v1/spools/{spool_id}", headers=admin()).json()["product"]["id"]

    response = client.post(
        "/api/v1/spools", json={"product_id": product_id}, headers=bearer(ha["token"])
    )

    assert response.status_code == 201, response.text
    [received] = response.json()["events"]
    assert (received["source"], received["token_name"]) == ("machine_token", "Kitchen HA")


def test_an_undo_with_a_token_records_the_token(client: TestClient, token: str, ha: dict) -> None:
    received = scan(client, token, SyntheticTag(), "received")

    response = client.post(
        f"/api/v1/events/{received['event_id']}/revert", headers=bearer(ha["token"])
    )

    assert response.status_code == 200, response.text
    undo = _newest_event(client)
    assert (undo["type"], undo["source"], undo["token_name"]) == (
        "revert",
        "machine_token",
        "Kitchen HA",
    )


def test_the_token_name_still_shows_once_the_token_is_revoked(
    client: TestClient, ha: dict, spool_id: int
) -> None:
    client.post(
        f"/api/v1/spools/{spool_id}/events", json={"action": "opened"}, headers=bearer(ha["token"])
    )

    assert client.delete(f"/api/v1/tokens/{ha['id']}", headers=admin()).status_code == 204

    assert _newest_event(client)["token_name"] == ha["name"]
    [opened, _] = client.get(f"/api/v1/spools/{spool_id}", headers=admin()).json()["events"]
    assert opened["token_name"] == ha["name"]


def test_an_event_a_token_made_before_tokens_were_recorded_shows_as_a_token(
    client: TestClient, db: Session, spool_id: int
) -> None:
    # As stored before #340: by hand, with no user and no token.
    when = utcnow()
    db.add(
        Event(
            spool_id=spool_id,
            type=EventType.OPENED,
            source=EventSource.UI,
            occurred_at=when,
            recorded_at=when,
        )
    )
    db.commit()

    event = _newest_event(client)

    assert (event["type"], event["source"]) == ("opened", "ui")
    assert (event["username"], event["token_name"]) == (None, "a token")


def test_a_persons_events_are_unchanged(app: FastAPI, client: TestClient, spool_id: int) -> None:
    person = signed_in(app, Role.EDITOR, username="frank")

    response = person.post(
        f"/api/v1/spools/{spool_id}/events", json={"action": "opened"}, headers=CSRF
    )

    event = response.json()["event"]
    assert (event["source"], event["username"], event["token_name"]) == ("ui", "frank", None)


def test_a_scan_has_no_token_name(client: TestClient, spool_id: int) -> None:
    event = _newest_event(client)

    assert (event["source"], event["device_name"], event["token_name"]) == (
        "scanner",
        "Shelf",
        None,
    )


def test_a_token_reopening_an_empty_spool_is_a_correction_as_in_the_web_app(
    client: TestClient, ha: dict, spool_id: int
) -> None:
    path = f"/api/v1/spools/{spool_id}/events"
    client.post(path, json={"action": "empty"}, headers=bearer(ha["token"]))

    response = client.post(path, json={"action": "opened"}, headers=bearer(ha["token"]))

    body = response.json()
    assert (body["outcome"], body["event"]["flagged"]) == ("applied", False)
    assert body["spool"]["state"] == "open"


def test_activity_can_show_only_a_tokens_events(
    client: TestClient, ha: dict, spool_id: int
) -> None:
    client.post(
        f"/api/v1/spools/{spool_id}/events", json={"action": "opened"}, headers=bearer(ha["token"])
    )

    page = client.get("/api/v1/events?source=machine_token", headers=admin()).json()

    assert [(e["type"], e["token_name"]) for e in page["items"]] == [("opened", "Kitchen HA")]
