"""Helpers for API tests: auth headers, device registration, scan bodies, users and tokens.

Signing in, users' accounts and machine tokens are served by the Rust front door (`server-rs/`),
which these tests run without, so the helpers write what it would to the database."""

import secrets
from collections.abc import Iterator
from contextlib import contextmanager
from datetime import datetime, timedelta
from typing import Any
from uuid import uuid4

from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import object_session

from rollcall.api.views import spool_row
from rollcall.auth import MACHINE_TOKEN_PREFIX, SESSION_COOKIE, hash_token
from rollcall.config import Settings
from rollcall.db.models import MachineToken, Spool, User, UserSession
from rollcall.db.notification_models import NotificationChoice
from rollcall.db.types import utcnow
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Channel, NotificationKind, Role
from rollcall.main import create_app
from rollcall.services.accounts import create_user

ADMIN_TOKEN = "test-admin-token-0123456789abcdef"  # noqa: S105 - test value
BASE_URL = "https://testserver"
LAN_CLIENT = ("192.168.1.20", 50000)
INTERNET_CLIENT = ("203.0.113.7", 50000)


def admin() -> dict[str, str]:
    return {"Authorization": f"Bearer {ADMIN_TOKEN}"}


def bearer(token: str) -> dict[str, str]:
    return {"Authorization": f"Bearer {token}"}


def register(client: TestClient, device_id: str = "scanner-1") -> str:
    response = client.post(
        "/api/v1/devices", json={"id": device_id, "name": "Shelf"}, headers=admin()
    )
    assert response.status_code == 201, response.text
    return response.json()["token"]


def scan_body(
    tag: SyntheticTag,
    action: str,
    *,
    device_id: str = "scanner-1",
    scanned_at: datetime | None = None,
    **overrides: Any,
) -> dict[str, Any]:
    body: dict[str, Any] = {
        "event_id": str(uuid4()),
        "device_id": device_id,
        "action": action,
        "tag_uid": tag.tag_uid.hex().upper(),
        "blocks": tag.data_blocks(),
        "read_ok": True,
        "fw_version": "0.1.0",
    }
    if scanned_at is not None:
        body["scanned_at"] = scanned_at.isoformat()
    body.update(overrides)
    return body


def post_scan(client: TestClient, token: str, body: dict[str, Any]) -> dict[str, Any]:
    response = client.post("/api/v1/scans", json=body, headers=bearer(token))
    assert response.status_code == 200, response.text
    return response.json()


def scan(
    client: TestClient, token: str, tag: SyntheticTag, action: str, **kw: Any
) -> dict[str, Any]:
    return post_scan(client, token, scan_body(tag, action, **kw))


def listed_spools(client: TestClient, product_id: int | None = None) -> list[dict[str, Any]]:
    """Every spool, or a product's, newest first, each as the API shows it. The list's own route
    is in the Rust front door (`server-rs/`), which these tests run without."""
    query = select(Spool).order_by(Spool.id.desc())
    if product_id is not None:
        query = query.where(Spool.product_id == product_id)
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        return [spool_row(spool).model_dump(mode="json") for spool in session.scalars(query)]


# --- Web app users ------------------------------------------------------------------------

PASSWORD = "correct horse battery"  # noqa: S105 - test value
CSRF = {"X-Requested-With": "rollcall"}


def make_user(
    app: FastAPI, username: str, role: Role, password: str = PASSWORD, *, requester: bool = False
) -> int:
    with app.state.session_factory() as session:
        user = create_user(session, username, password, role, requester=requester)
        session.commit()
        return user.id


def login(web: TestClient, username: str) -> None:
    """Sign the browser in as the user."""
    app = web.app
    token = secrets.token_urlsafe(32)
    now = utcnow()
    days = app.state.settings_store.session_days()  # type: ignore[attr-defined]
    with app.state.session_factory() as session:  # type: ignore[attr-defined]
        user = session.scalars(select(User).where(User.username == username)).one()
        expires_at = now + timedelta(days=days)
        session.add(UserSession(token_hash=hash_token(token), user=user, expires_at=expires_at))
        session.commit()
    web.cookies.set(SESSION_COOKIE, token)


@contextmanager
def account(web: TestClient) -> Iterator[User]:
    """The account of the browser's signed-in user, saved at the end."""
    signed_in = UserSession.token_hash == hash_token(web.cookies[SESSION_COOKIE])
    with web.app.state.session_factory() as session:  # type: ignore[attr-defined]
        yield session.scalars(select(User).join(User.sessions).where(signed_in)).one()
        session.commit()


def change_user(web: TestClient, **values: Any) -> None:
    """Change the signed-in user's account, as they or an Admin would."""
    with account(web) as user:
        for name, value in values.items():
            setattr(user, name, value)


def choose(web: TestClient, kind: str, channel: str, on: bool) -> None:
    """The signed-in user chooses whether to be told about `kind` on `channel`."""
    with account(web) as user:
        choice = NotificationChoice(
            user_id=user.id, kind=NotificationKind(kind), channel=Channel(channel), on=on
        )
        object_session(user).merge(choice)


def browser(app: FastAPI, client: tuple[str, int] = LAN_CLIENT) -> TestClient:
    """Another browser on the same running app (the `client` fixture started it)."""
    return TestClient(app, base_url=BASE_URL, client=client)


def signed_in(
    app: FastAPI,
    role: Role,
    client: tuple[str, int] = LAN_CLIENT,
    username: str | None = None,
    *,
    requester: bool = False,
) -> TestClient:
    """A browser signed in as a new user with `role` (and Requester, if asked)."""
    name = username or f"{role.value}-user"
    make_user(app, name, role, requester=requester)
    session = browser(app, client)
    login(session, name)
    return session


def make_token(
    client: TestClient, role: Role = Role.VIEWER, name: str = "Home Assistant"
) -> dict[str, Any]:
    """A new machine token, with the token itself."""
    token = MACHINE_TOKEN_PREFIX + secrets.token_urlsafe(32)
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        made = MachineToken(name=name, role=role, token_hash=hash_token(token))
        session.add(made)
        session.commit()
        return {"id": made.id, "name": name, "role": role.value, "token": token}


def revoke_token(client: TestClient, token_id: int) -> None:
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        session.get_one(MachineToken, token_id).revoked_at = utcnow()
        session.commit()


@contextmanager
def over_plain_http(db_url: str) -> Iterator[tuple[FastAPI, TestClient]]:
    """An app with `cookie_secure` off, and a browser on the LAN reaching it over plain HTTP."""
    settings = Settings(
        database_url=db_url, admin_token=ADMIN_TOKEN, cookie_secure=False, _env_file=None
    )
    app = create_app(settings)
    with TestClient(app, base_url="http://testserver", client=LAN_CLIENT) as web:
        yield app, web


# Every print request route and the lowest role allowed (None: depends on the request),
# checked by requests/test_request_security.py.
_REQUESTS = "/api/v1/requests"
UPLOADS = f"{_REQUESTS}/uploads"
PHOTO_UPLOADS = f"{_REQUESTS}/photo-uploads"
A_PHOTO = f"{_REQUESTS}/1/photos/00000000-0000-0000-0000-000000000001"
REQUEST_ROUTES = [
    ("get", _REQUESTS, Role.EDITOR),
    ("post", _REQUESTS, None),
    ("get", f"{_REQUESTS}/count", Role.EDITOR),
    ("get", f"{_REQUESTS}/1", Role.EDITOR),
    ("patch", f"{_REQUESTS}/1", None),
    ("post", f"{_REQUESTS}/1/priority", Role.EDITOR),
    ("post", f"{_REQUESTS}/1/moves", Role.EDITOR),
    ("post", UPLOADS, None),
    ("get", f"{_REQUESTS}/1/file", Role.EDITOR),
    ("post", PHOTO_UPLOADS, None),
    ("post", f"{_REQUESTS}/1/photos", None),
    ("delete", A_PHOTO, None),
    ("get", A_PHOTO, Role.EDITOR),
    ("put", f"{_REQUESTS}/1/choices/1/grams", Role.EDITOR),
    ("post", f"{_REQUESTS}/1/choices/1/holds", Role.EDITOR),
    ("put", f"{_REQUESTS}/1/holds/1", Role.EDITOR),
    ("delete", f"{_REQUESTS}/1/holds/1?from_status=queued", Role.EDITOR),
    ("post", f"{_REQUESTS}/1/next-to-print", None),
    ("put", f"{_REQUESTS}/1/job-count", None),
    ("post", f"{_REQUESTS}/1/print-jobs", None),
    ("delete", f"{_REQUESTS}/1/print-jobs/1?from_status=queued", None),
    ("put", "/api/v1/print-jobs/1/result", None),
    ("put", "/api/v1/print-jobs/1/usage/1", None),
]


# Every collection route, checked by requests/test_collection_security.py: each is for
# signed-in people only, so none has a role a token could hold.
_COLLECTIONS = "/api/v1/collections"
COLLECTION_ROUTES = [
    ("get", _COLLECTIONS),
    ("post", _COLLECTIONS),
    ("get", f"{_COLLECTIONS}/1"),
    ("patch", f"{_COLLECTIONS}/1"),
    ("put", f"{_COLLECTIONS}/1/owner"),
    ("get", f"{_COLLECTIONS}/labels"),
    ("put", f"{_COLLECTIONS}/1/labels"),
    ("delete", f"{_COLLECTIONS}/1"),
    ("get", f"{_COLLECTIONS}/totals"),
    ("put", "/api/v1/requests/1/collection"),
    ("put", f"{_COLLECTIONS}/1/print-jobs/1"),
    ("delete", f"{_COLLECTIONS}/1/print-jobs/1"),
]
