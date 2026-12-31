"""Print request tests: the server with a small catalog in its database, so
filament choices can name catalog colors, and a model-file directory per test."""

from collections.abc import Iterator
from pathlib import Path

import catalog_rows
import pytest
from api_helpers import ADMIN_TOKEN, BASE_URL, LAN_CLIENT, register
from fake_outbox import FakeOutbox
from fastapi import FastAPI
from fastapi.testclient import TestClient
from front_door import serve_requests
from sqlalchemy.orm import Session
from stock_helpers import saved

from rollcall.config import Settings
from rollcall.main import create_app


@pytest.fixture
def outbox() -> FakeOutbox:
    """Where the server's emails go instead of a mail server."""
    return FakeOutbox()


@pytest.fixture
def app(db_url: str, outbox: FakeOutbox) -> FastAPI:
    settings = Settings(database_url=db_url, admin_token=ADMIN_TOKEN, _env_file=None)
    return serve_requests(create_app(settings, mail_transport=outbox))


@pytest.fixture
def client(app: FastAPI) -> Iterator[TestClient]:
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT) as client:
        with saved(client) as session:
            catalog_rows.fill(session)
        yield client


@pytest.fixture
def token(client: TestClient) -> str:
    return register(client)


@pytest.fixture
def db(app: FastAPI, client: TestClient) -> Iterator[Session]:
    with app.state.session_factory() as session:
        yield session


@pytest.fixture
def files_dir(db_url: str) -> Path:
    """Where the server keeps model files: beside the database."""
    return Path(db_url.removeprefix("sqlite:///")).parent / "request-files"
