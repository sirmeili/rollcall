"""User accounts, made for tests and the browser tests' seed. The real ones are made by the Rust
front door (`server-rs/src/accounts/`, `server-rs/src/tools/rc_admin/`)."""

import re

from argon2 import PasswordHasher
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import User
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
