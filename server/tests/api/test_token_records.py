"""Other records a machine token's write leaves with no user record the token, and name it
where a person would be named, even once it is revoked (#341): a flagged event's review and
a machine token made with a token."""

import pytest
from api_helpers import admin, bearer, scan
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from test_machine_tokens import make_token

from rollcall.db.models import Event, Setting
from rollcall.db.types import utcnow
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role


@pytest.fixture
def ha(client: TestClient) -> dict:
    return make_token(client, Role.EDITOR, name="Kitchen HA")


def _flagged(client: TestClient, token: str) -> str:
    return scan(client, token, SyntheticTag(), "empty")["event_id"]  # empty on an unknown spool


def test_a_flagged_event_a_token_accepts_is_reviewed_by_the_token(
    client: TestClient, token: str, ha: dict
) -> None:
    event_id = _flagged(client, token)

    response = client.post(f"/api/v1/review/events/{event_id}/accept", headers=bearer(ha["token"]))

    assert response.status_code == 200, response.text
    assert response.json()["reviewed_by"] == "Kitchen HA"
    assert client.delete(f"/api/v1/tokens/{ha['id']}", headers=admin()).status_code == 204
    [event] = client.get("/api/v1/events", headers=admin()).json()["items"]
    assert event["reviewed_by"] == "Kitchen HA"


def test_an_event_a_token_accepted_before_tokens_were_recorded_is_reviewed_by_a_token(
    client: TestClient, db: Session, token: str
) -> None:
    event_id = _flagged(client, token)
    # As stored before #341: reviewed, with no user and no token.
    event = db.scalars(db.query(Event).statement).one()
    event.reviewed_at = utcnow()
    db.commit()

    [read] = client.get("/api/v1/events", headers=admin()).json()["items"]

    assert (read["id"], read["reviewed_by"]) == (event_id, "a token")


def test_an_event_not_reviewed_is_reviewed_by_no_one(client: TestClient, token: str) -> None:
    _flagged(client, token)

    [read] = client.get("/api/v1/events", headers=admin()).json()["items"]

    assert read["reviewed_by"] is None


def test_a_token_made_with_an_admin_token_is_made_by_that_token(client: TestClient) -> None:
    agent = make_token(client, Role.ADMIN, name="Agent")

    response = client.post(
        "/api/v1/tokens",
        json={"name": "Garage HA", "role": "viewer"},
        headers=bearer(agent["token"]),
    )

    assert response.status_code == 201, response.text
    assert client.delete(f"/api/v1/tokens/{agent['id']}", headers=admin()).status_code == 204
    made = {t["name"]: t for t in client.get("/api/v1/tokens", headers=admin()).json()}
    assert made["Garage HA"]["created_by"] == "Agent"


def test_a_setting_an_admin_token_saves_records_the_token(client: TestClient, db: Session) -> None:
    agent = make_token(client, Role.ADMIN, name="Agent")

    response = client.put(
        "/api/v1/settings/general",
        json={"values": {"session_days": "7"}},
        headers=bearer(agent["token"]),
    )

    assert response.status_code == 200, response.text
    saved = db.get_one(Setting, "session_days")
    assert (saved.updated_by, saved.updated_by_token_id) == (None, agent["id"])
