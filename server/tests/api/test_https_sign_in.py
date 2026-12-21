"""With `cookie_secure` on, sign-in over plain HTTP is refused, since the client would drop
the Secure session cookie."""

from collections.abc import Iterator
from contextlib import contextmanager

import pytest
from api_helpers import ADMIN_TOKEN, CSRF, LAN_CLIENT, PASSWORD, login, make_user
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from sqlalchemy import func, select

from rollcall.config import Settings
from rollcall.db.models import UserSession
from rollcall.domain.enums import Role
from rollcall.main import create_app

PROXY = ("172.30.0.10", 50000)
HTTPS_ONLY = {"detail": "sign-in needs https"}


@contextmanager
def server(db_url: str, *, cookie_secure: bool = True) -> Iterator[FastAPI]:
    settings = Settings(
        database_url=db_url,
        admin_token=ADMIN_TOKEN,
        cookie_secure=cookie_secure,
        forwarded_allow_ips=PROXY[0],
        _env_file=None,
    )
    app = create_app(settings)
    with TestClient(app, base_url="https://testserver", client=LAN_CLIENT):
        make_user(app, "alice", Role.EDITOR)
        yield app


def _sessions(app: FastAPI) -> int:
    with app.state.session_factory() as session:
        return session.scalar(select(func.count()).select_from(UserSession)) or 0


def _login(
    app: FastAPI,
    base_url: str,
    *,
    peer: tuple[str, int] = LAN_CLIENT,
    proto: str | None = None,
    password: str = PASSWORD,
) -> Response:
    headers = dict(CSRF)
    if proto is not None:
        headers["X-Forwarded-Proto"] = proto
    web = TestClient(app, base_url=base_url, client=peer)
    return web.post(
        "/api/v1/auth/login", json={"username": "alice", "password": password}, headers=headers
    )


def test_plain_http_sign_in_is_refused_with_the_https_message(db_url: str) -> None:
    with server(db_url) as app:
        response = _login(app, "http://rollcall.lan:8000")

        assert response.status_code == 403
        assert response.json() == HTTPS_ONLY
        assert "set-cookie" not in response.headers
        assert _sessions(app) == 0


def test_refusals_are_not_counted_by_the_throttle(db_url: str) -> None:
    with server(db_url) as app:
        for _ in range(25):
            wrong = _login(app, "http://rollcall.lan", password="wrong!")  # noqa: S106 - test value
            assert wrong.status_code == 403

        assert _login(app, "https://rollcall.lan").status_code == 200


@pytest.mark.parametrize(
    ("base_url", "peer", "proto"),
    [
        ("https://rollcall.lan", LAN_CLIENT, None),
        ("http://rollcall:8000", PROXY, "https"),
        ("http://rollcall:8000", PROXY, "HTTPS"),
        ("http://rollcall:8000", PROXY, "http, https"),
        ("http://localhost:8000", LAN_CLIENT, None),
        ("http://127.0.0.1:8001", LAN_CLIENT, None),
        ("http://[::1]:8001", LAN_CLIENT, None),
    ],
)
def test_https_and_loopback_sign_in_still_works(
    db_url: str, base_url: str, peer: tuple[str, int], proto: str | None
) -> None:
    with server(db_url) as app:
        response = _login(app, base_url, peer=peer, proto=proto)

        assert response.status_code == 200
        assert "rc_session=" in response.headers["set-cookie"]


@pytest.mark.parametrize(
    ("peer", "proto"),
    [
        (LAN_CLIENT, "https"),  # not a configured proxy: the header is not believed
        (PROXY, "http"),
        (PROXY, "https, http"),  # the left entry may have come from the client
        (PROXY, None),
    ],
)
def test_plain_http_stays_refused_without_a_trusted_https_header(
    db_url: str, peer: tuple[str, int], proto: str | None
) -> None:
    with server(db_url) as app:
        assert _login(app, "http://rollcall:8000", peer=peer, proto=proto).json() == HTTPS_ONLY


def test_with_cookie_secure_off_plain_http_sign_in_works(db_url: str) -> None:
    with server(db_url, cookie_secure=False) as app:
        assert login(TestClient(app, base_url="http://rollcall.lan"), "alice").status_code == 200
