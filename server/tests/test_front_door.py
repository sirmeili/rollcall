"""What the Rust front door asks the Python server behind it (ADR-0034)."""

import pytest
from fastapi.testclient import TestClient

from rollcall import front_door
from rollcall.front_door import ALIVE_PATH


def test_the_front_door_can_tell_this_app_is_alive(
    db_url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("DATABASE_URL", db_url)
    with TestClient(front_door.create_app()) as client:
        answer = client.get(ALIVE_PATH)

    assert (answer.status_code, answer.json()) == (200, {})
