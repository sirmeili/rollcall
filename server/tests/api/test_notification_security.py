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
from stock_helpers import add_product, add_spool

from rollcall.config import Settings
from rollcall.domain.enums import Role
from rollcall.main import create_app

# The print request tests' helpers: email set up, what was sent, and submitting a request.
sys.path.insert(0, str(Path(__file__).parent / "requests"))

from email_helpers import PUBLIC_URL, email_on, sent  # noqa: E402
from front_door import serve_requests  # noqa: E402
from request_helpers import REQUESTS, person, request_body  # noqa: E402


@pytest.fixture
def outbox() -> FakeOutbox:
    """Where the server's emails go instead of a mail server."""
    return FakeOutbox()


@pytest.fixture
def app(db_url: str, outbox: FakeOutbox) -> FastAPI:
    settings = Settings(database_url=db_url, admin_token=ADMIN_TOKEN, _env_file=None)
    return serve_requests(create_app(settings, mail_transport=outbox))


def test_links_ignore_the_requests_host_header(
    app: FastAPI, client: TestClient, outbox: FakeOutbox
) -> None:
    email_on(client)
    boss = signed_in(app, Role.ADMIN, username="boss")
    change_user(boss, email="boss@example.com")
    sam = person(app, "sam")
    black = add_product(client, "Black", "000000FF")
    add_spool(client, black)

    response = sam.post(
        REQUESTS,
        json=request_body(choices=[{"product_id": black, "note": ""}]),
        headers={**CSRF, "Host": "evil.example.net"},
    )

    assert response.status_code == 201
    [message] = sent(app, outbox)
    assert "evil.example.net" not in text_of(message)
    assert f"{PUBLIC_URL}/requests/{response.json()['id']}" in text_of(message)
