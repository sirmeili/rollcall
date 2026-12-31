"""Security suite: a notification email's link comes from PUBLIC_URL, never from the incoming
request's Host header. That only the user reads and changes their notification settings is tested
in `server-rs/tests/account.rs`, with the route."""

import sys
from pathlib import Path

import pytest
from api_helpers import ADMIN_TOKEN, CSRF, change_user, signed_in
from fake_outbox import FakeOutbox, text_of
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from test_shopping_list_by_hand import _black

from rollcall.config import Settings
from rollcall.domain.enums import Role
from rollcall.main import create_app

# The request email tests' helpers: email set up, choosing a kind, and what was sent.
sys.path.insert(0, str(Path(__file__).parent / "requests"))

from email_helpers import PUBLIC_URL, email_on, notify, sent  # noqa: E402


@pytest.fixture
def outbox() -> FakeOutbox:
    """Where the server's emails go instead of a mail server."""
    return FakeOutbox()


@pytest.fixture
def app(db_url: str, outbox: FakeOutbox) -> FastAPI:
    settings = Settings(database_url=db_url, admin_token=ADMIN_TOKEN, _env_file=None)
    return create_app(settings, mail_transport=outbox)


def test_links_ignore_the_requests_host_header(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, db: Session
) -> None:
    email_on(client)
    boss = signed_in(app, Role.ADMIN, username="boss")
    change_user(boss, email="boss@example.com")
    notify(boss, "suggestion", True)
    vic = signed_in(app, Role.VIEWER, username="vic")
    black = _black(db)

    response = vic.post(
        "/api/v1/shopping-list/suggestions",
        json={"product_id": black.id, "spools": 1},
        headers={**CSRF, "Host": "evil.example.net"},
    )

    assert response.status_code == 200
    [message] = sent(app, outbox)
    assert "evil.example.net" not in text_of(message)
    assert f"{PUBLIC_URL}/shopping-list" in text_of(message)
