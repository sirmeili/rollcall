from collections.abc import Iterator

import pytest
from fake_outbox import FakeOutbox
from fake_push_outbox import FakePushOutbox
from fastapi import FastAPI
from fastapi.testclient import TestClient

from rollcall.config import Settings
from rollcall.main import create_app


@pytest.fixture
def outbox() -> FakeOutbox:
    """Where the server's emails go instead of a mail server."""
    return FakeOutbox()


@pytest.fixture
def pushes() -> FakePushOutbox:
    """Where the server's phone notifications go instead of a push service."""
    return FakePushOutbox()


@pytest.fixture
def settings(db_url: str) -> Settings:
    return Settings(database_url=db_url, _env_file=None)


@pytest.fixture
def app(settings: Settings, outbox: FakeOutbox, pushes: FakePushOutbox) -> Iterator[FastAPI]:
    """The app, running until the test ends."""
    app = create_app(settings, mail_transport=outbox, push_transport=pushes)
    with TestClient(app):
        yield app
