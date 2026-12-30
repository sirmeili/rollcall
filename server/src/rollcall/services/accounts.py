"""User accounts for `rc-admin`, and browser sessions. Signing in and the web app's account pages
are in the Rust front door (`server-rs/src/accounts/`)."""

import hashlib
import re
from datetime import datetime, timedelta

from argon2 import PasswordHasher
from sqlalchemy import delete, select
from sqlalchemy.orm import Session

from rollcall.db.models import User, UserSession
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role

MIN_PASSWORD = 12
MAX_PASSWORD = 256
USERNAME_PATTERN = re.compile(r"^[a-z0-9][a-z0-9._-]{2,31}$")

_hasher = PasswordHasher()  # Argon2id with the library's current recommended parameters


class AccountError(ValueError):
    """A request about accounts that cannot be carried out."""


class UsernameTaken(AccountError):
    """Another account already has this username."""


def normalize_username(username: str) -> str:
    name = username.strip().lower()
    if not USERNAME_PATTERN.fullmatch(name):
        raise AccountError(
            "usernames are 3 to 32 characters: letters, digits, '.', '_' or '-', "
            "starting with a letter or digit"
        )
    return name


def check_password_rules(password: str) -> None:
    if not MIN_PASSWORD <= len(password) <= MAX_PASSWORD:
        raise AccountError(f"passwords must be {MIN_PASSWORD} to {MAX_PASSWORD} characters")


def hash_password(password: str) -> str:
    check_password_rules(password)
    return _hasher.hash(password)


def create_user(
    session: Session, username: str, password: str, role: Role, *, requester: bool = False
) -> User:
    name = normalize_username(username)
    if session.scalar(select(User).where(User.username == name)) is not None:
        raise UsernameTaken("that username is taken")
    user = User(
        username=name, password_hash=hash_password(password), role=role, requester=requester
    )
    session.add(user)
    session.flush()
    return user


def set_password(session: Session, user: User, password: str) -> None:
    """Change a password and end the user's sessions."""
    user.password_hash = hash_password(password)
    user.password_changed_at = utcnow()
    end_sessions(session, user)


def end_sessions(session: Session, user: User) -> None:
    session.execute(delete(UserSession).where(UserSession.user_id == user.id))
    session.expire(user, ["sessions"])


# --- Sessions ----------------------------------------------------------------------------

SESSION_TOUCH_INTERVAL = timedelta(minutes=5)


def hash_session_token(token: str) -> str:
    return hashlib.sha256(token.encode()).hexdigest()


def renew_session(found: UserSession, days: int, now: datetime) -> bool:
    """Extend a session in use to `days` from now when less than half of that is left.
    Returns whether it was renewed (the caller saves it and sends a fresh cookie)."""
    if found.expires_at - now >= timedelta(days=days) / 2:
        return False
    found.expires_at = now + timedelta(days=days)
    return True


def find_session(session: Session, token: str, now: datetime) -> UserSession | None:
    """The live session for a cookie value; expired ones are deleted."""
    found = session.scalar(
        select(UserSession).where(UserSession.token_hash == hash_session_token(token))
    )
    if found is None:
        return None
    if found.expires_at <= now or found.user.disabled_at is not None:
        session.delete(found)
        session.commit()
        return None
    if now - found.last_seen_at >= SESSION_TOUCH_INTERVAL:
        found.last_seen_at = now
        session.commit()
    return found
