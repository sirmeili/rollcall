import secrets
from datetime import datetime, timedelta

import pytest
from argon2 import PasswordHasher
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import User, UserSession
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role
from rollcall.services.accounts import (
    SESSION_TOUCH_INTERVAL,
    AccountError,
    UsernameTaken,
    create_user,
    end_sessions,
    find_session,
    hash_session_token,
    normalize_username,
    set_password,
)

PASSWORD = "correct horse battery"  # noqa: S105 - test value


def start_session(session: Session, user: User, days: int, now: datetime) -> str:
    """A session as the front door starts one; returns the cookie's value."""
    token = secrets.token_urlsafe(8)
    hashed = hash_session_token(token)
    expires_at = now + timedelta(days=days)
    session.add(
        UserSession(
            token_hash=hashed, user=user, created_at=now, last_seen_at=now, expires_at=expires_at
        )
    )
    return token


@pytest.mark.parametrize(
    ("raw", "expected"), [(" Alice ", "alice"), ("a.b_c-d", "a.b_c-d"), ("x" * 32, "x" * 32)]
)
def test_usernames_are_normalized(raw: str, expected: str) -> None:
    assert normalize_username(raw) == expected


@pytest.mark.parametrize("raw", ["ab", "x" * 33, "_alice", "al ice", "alice!", "ålice"])
def test_bad_usernames_are_refused(raw: str) -> None:
    with pytest.raises(AccountError):
        normalize_username(raw)


@pytest.mark.parametrize("password", ["x" * 11, "x" * 257])
def test_password_length_is_enforced(session: Session, password: str) -> None:
    with pytest.raises(AccountError, match="12 to 256"):
        create_user(session, "alice", password, Role.VIEWER)


def test_passwords_are_stored_as_argon2id(session: Session) -> None:
    user = create_user(session, "alice", PASSWORD, Role.VIEWER)

    assert user.password_hash.startswith("$argon2id$")
    assert PASSWORD not in user.password_hash


def test_usernames_are_unique_regardless_of_case(session: Session) -> None:
    create_user(session, "alice", PASSWORD, Role.VIEWER)

    with pytest.raises(UsernameTaken):
        create_user(session, "ALICE", PASSWORD, Role.VIEWER)


def test_set_password_ends_the_users_sessions(session: Session) -> None:
    user = create_user(session, "alice", PASSWORD, Role.VIEWER)
    now = utcnow()
    start_session(session, user, 30, now)
    start_session(session, user, 30, now)
    session.flush()
    before = user.password_changed_at

    set_password(session, user, "another long password")

    assert session.scalars(select(UserSession)).all() == []
    assert user.password_changed_at >= before
    assert PasswordHasher().verify(user.password_hash, "another long password")


def test_end_sessions_ends_all(session: Session) -> None:
    user = create_user(session, "alice", PASSWORD, Role.VIEWER)
    start_session(session, user, 30, utcnow())
    session.flush()

    end_sessions(session, user)

    assert user.sessions == []


def test_a_session_is_found_by_its_token(session: Session) -> None:
    user = create_user(session, "alice", PASSWORD, Role.VIEWER)
    now = utcnow()

    token = start_session(session, user, 30, now)
    session.flush()

    found = find_session(session, token, now)
    assert found is not None and found.user is user
    assert find_session(session, "unknown", now) is None


def test_expired_sessions_are_deleted(session: Session) -> None:
    user = create_user(session, "alice", PASSWORD, Role.VIEWER)
    now = utcnow()
    token = start_session(session, user, 1, now)
    session.commit()

    assert find_session(session, token, now + timedelta(days=1)) is None
    assert session.scalars(select(UserSession)).all() == []


def test_sessions_of_disabled_users_are_deleted(session: Session) -> None:
    user = create_user(session, "alice", PASSWORD, Role.VIEWER)
    now = utcnow()
    token = start_session(session, user, 30, now)
    user.disabled_at = now
    session.commit()

    assert find_session(session, token, now) is None
    assert session.scalars(select(User)).one().sessions == []


def test_last_seen_is_updated_at_most_every_few_minutes(session: Session) -> None:
    user = create_user(session, "alice", PASSWORD, Role.VIEWER)
    now = utcnow()
    token = start_session(session, user, 30, now)
    session.commit()

    soon = now + timedelta(minutes=1)
    assert find_session(session, token, soon).last_seen_at == now
    later = now + SESSION_TOUCH_INTERVAL
    assert find_session(session, token, later).last_seen_at == later
