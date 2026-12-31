"""Helpers for API tests: auth headers, device registration, users and tokens.

Signing in, users' accounts, machine tokens, scanners and phones are served by the Rust front
door (`server-rs/`), which these tests run without, so the helpers write what it would to the
database."""

import secrets
from collections.abc import Iterable, Iterator
from contextlib import contextmanager
from datetime import timedelta
from typing import Any

from fastapi import FastAPI, Request
from fastapi.testclient import TestClient
from pydantic import BaseModel
from sqlalchemy import inspect, select
from sqlalchemy.orm import object_session

from rollcall.api import catalog, shopping_list
from rollcall.api.stock import get_inventory
from rollcall.auth import (
    DEVICE_TOKEN_PREFIX,
    MACHINE_TOKEN_PREFIX,
    SESSION_COOKIE,
    Principal,
    hash_token,
)
from rollcall.config import Settings
from rollcall.db.models import Base, Device, Event, MachineToken, Spool, User, UserSession
from rollcall.db.notification_models import NotificationChoice
from rollcall.db.types import utcnow
from rollcall.domain.enums import Channel, NotificationKind, Role
from rollcall.main import create_app
from rollcall.services import queries
from rollcall.services.accounts import create_user
from rollcall.services.shopping_list import duplicates

ADMIN_TOKEN = "test-admin-token-0123456789abcdef"  # noqa: S105 - test value
BASE_URL = "https://testserver"
LAN_CLIENT = ("192.168.1.20", 50000)
INTERNET_CLIENT = ("203.0.113.7", 50000)


def admin() -> dict[str, str]:
    return {"Authorization": f"Bearer {ADMIN_TOKEN}"}


def bearer(token: str) -> dict[str, str]:
    return {"Authorization": f"Bearer {token}"}


def save_settings(client: TestClient, values: dict[str, str]) -> None:
    """Save app settings, as the front door does for every group but Home Assistant's."""
    client.app.state.settings_store.save(values)  # type: ignore[attr-defined]


def register(client: TestClient, device_id: str = "scanner-1") -> str:
    """A new shared scanner; its token."""
    token = DEVICE_TOKEN_PREFIX + secrets.token_urlsafe(32)
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        session.add(Device(id=device_id, name="Shelf", token_hash=hash_token(token)))
        session.commit()
    return token


def revoke_device(client: TestClient, device_id: str) -> None:
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        session.get_one(Device, device_id).revoked_at = utcnow()
        session.commit()


# What is in the database of the stock and its events. The routes that show them are in the Rust
# front door (`server-rs/`), with their tests.


def _shown(rows: Iterable[BaseModel]) -> list[dict[str, Any]]:
    return [row.model_dump(mode="json") for row in rows]


def shown_inventory(client: TestClient) -> list[dict[str, Any]]:
    """Every product with its spool counts and available grams, by name."""
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        return _shown(get_inventory(session))


def shown_products(client: TestClient) -> list[dict[str, Any]]:
    return [card["product"] for card in shown_inventory(client)]


def shown_product(client: TestClient, product_id: int) -> dict[str, Any]:
    [card] = [c for c in shown_inventory(client) if c["product"]["id"] == product_id]
    return card


def listed_spools(client: TestClient, product_id: int | None = None) -> list[dict[str, Any]]:
    """Every spool, or a product's, newest first."""
    query = select(Spool).order_by(Spool.id.desc())
    if product_id is not None:
        query = query.where(Spool.product_id == product_id)
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        return [_columns(spool) for spool in session.scalars(query)]


def shown_events(client: TestClient) -> list[dict[str, Any]]:
    """Every event, newest first."""
    query = select(Event).order_by(Event.recorded_at.desc(), Event.id)
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        return [_columns(event) for event in session.scalars(query)]


def shown_review(client: TestClient) -> dict[str, list[Any]]:
    """The IDs of what needs a person's attention."""
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        return {
            "flagged_events": [event.id for event in queries.flagged_events(session)],
            "unidentified_tags": [tag.uid for tag in queries.unidentified_tags(session)],
            "likely_empty": [spool.id for spool in queries.likely_empty(session)],
            "possible_duplicates": [found.id for found in duplicates.open_duplicates(session)],
        }


def shown_catalog(client: TestClient) -> dict[str, Any]:
    """The catalog, as the MCP tools read it."""
    with client.app.state.session_factory() as session:  # type: ignore[attr-defined]
        return catalog.read(Principal(), session, _request(client)).model_dump(mode="json")


def shown_shopping_list(web: TestClient) -> dict[str, Any]:
    """The shopping list as the signed-in user may see it; signed out, as an Admin may."""
    with web.app.state.session_factory() as session:  # type: ignore[attr-defined]
        cookie = web.cookies.get(SESSION_COOKIE)
        signed_in = UserSession.token_hash == hash_token(cookie or "")
        user = session.scalar(select(User).join(User.sessions).where(signed_in))
        listed = shopping_list.read(Principal(user=user), session, _request(web))
        return listed.model_dump(mode="json")


def _request(client: TestClient) -> Request:
    """A request to the running app, which the tools' reads take its settings from."""
    return Request({"type": "http", "app": client.app})


def _columns(row: Base) -> dict[str, Any]:
    return {column.key: getattr(row, column.key) for column in inspect(row).mapper.column_attrs}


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


def set_up_phone(web: TestClient, name: str = "Pixel 9") -> dict[str, str]:
    """A phone that the signed-in user set up: its device ID and its token."""
    phone = {
        "id": f"phone-{secrets.token_hex(4)}",
        "token": DEVICE_TOKEN_PREFIX + secrets.token_urlsafe(32),
    }
    with account(web) as user:
        device = Device(
            id=phone["id"], name=name, token_hash=hash_token(phone["token"]), user_id=user.id
        )
        object_session(user).add(device)
    return phone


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
