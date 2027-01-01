"""Helpers for the tests of a running app: its users, their phones and the saved settings. The
Rust front door (`server-rs/`) makes these in the real server, so the helpers write what it would
to the database."""

import hashlib
import secrets
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from typing import Any

from fastapi import FastAPI
from sqlalchemy.orm import Session

from rollcall.db.models import Device, User
from rollcall.db.notification_models import NotificationChoice
from rollcall.domain.enums import Channel, NotificationKind, Role
from rollcall.notifications.backup import backup_failed_sender
from rollcall.services.accounts import create_user

PASSWORD = "correct horse battery"  # noqa: S105 - test value


@dataclass(frozen=True)
class Person:
    """A user of a running app."""

    app: FastAPI
    id: int


@contextmanager
def saved(app: FastAPI) -> Iterator[Session]:
    """A session on the app's database, committed at the end."""
    with app.state.session_factory() as session:
        yield session
        session.commit()


def person(app: FastAPI, username: str, role: Role) -> Person:
    """A new user."""
    with saved(app) as session:
        return Person(app, create_user(session, username, PASSWORD, role).id)


def change_user(user: Person, **values: Any) -> None:
    """Change the user's account, as they or an Admin would."""
    with saved(user.app) as session:
        account = session.get_one(User, user.id)
        for name, value in values.items():
            setattr(account, name, value)


def choose(user: Person, kind: str, channel: str, on: bool) -> None:
    """The user chooses whether to be told about `kind` on `channel`."""
    choice = NotificationChoice(
        user_id=user.id, kind=NotificationKind(kind), channel=Channel(channel), on=on
    )
    with saved(user.app) as session:
        session.merge(choice)


def set_up_phone(user: Person, name: str = "Pixel 9") -> str:
    """A phone that the user set up: its device ID."""
    device_id = f"phone-{secrets.token_hex(4)}"
    token_hash = hashlib.sha256(device_id.encode()).hexdigest()
    with saved(user.app) as session:
        session.add(Device(id=device_id, name=name, token_hash=token_hash, user_id=user.id))
    return device_id


def save_settings(app: FastAPI, values: dict[str, str]) -> None:
    """Save app settings, as the front door does."""
    app.state.settings_store.save(values)


def backup_fails(app: FastAPI, reason: str = "the disk is full") -> None:
    """Tell the Admins that last night's backup failed."""
    backup_failed_sender(app.state.session_factory, app.state.notifier)(reason)
