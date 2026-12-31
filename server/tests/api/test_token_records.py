"""A setting that a machine token saves, with no user, records the token (#341)."""

from api_helpers import bearer, make_token
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session

from rollcall.db.models import Setting
from rollcall.domain.enums import Role


def test_a_setting_an_admin_token_saves_records_the_token(client: TestClient, db: Session) -> None:
    agent = make_token(client, Role.ADMIN, name="Agent")

    response = client.put(
        "/api/v1/settings/home-assistant",
        json={"values": {"ha_url": "http://ha.local:8123"}},
        headers=bearer(agent["token"]),
    )

    assert response.status_code == 200, response.text
    saved = db.get_one(Setting, "ha_url")
    assert (saved.updated_by, saved.updated_by_token_id) == (None, agent["id"])
