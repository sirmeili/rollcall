"""What the Rust front door asks the Python server behind it (ADR-0034)."""

from datetime import UTC, datetime, timedelta

import pytest
from fastapi.testclient import TestClient

from rollcall import front_door
from rollcall.front_door import ALIVE_PATH, EMAIL_PATH
from rollcall.mail.sender import Failure


def test_the_front_door_can_tell_this_app_is_alive(
    db_url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("DATABASE_URL", db_url)
    with TestClient(front_door.create_app()) as client:
        response = client.get(ALIVE_PATH)

    assert (response.status_code, response.json()) == (200, {})


def test_the_front_door_is_told_when_the_last_emails_were_sent(
    db_url: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("DATABASE_URL", db_url)
    at = datetime(2026, 11, 1, 9, tzinfo=UTC)
    app = front_door.create_app()
    with TestClient(app) as client:
        assert client.get(EMAIL_PATH).json() == {"last_success": None, "last_failure": None}

        mail = app.state.mail
        mail.last_success = at
        mail.last_failure = Failure(at + timedelta(microseconds=5), "It closed the connection.")
        told = client.get(EMAIL_PATH).json()

    assert told == {
        "last_success": "2026-11-01T09:00:00Z",
        "last_failure": {
            "at": "2026-11-01T09:00:00.000005Z",
            "message": "It closed the connection.",
        },
    }
