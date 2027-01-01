import pytest
from sqlalchemy.orm import Session

from rollcall.domain.enums import Role
from rollcall.services.accounts import (
    AccountError,
    UsernameTaken,
    create_user,
    normalize_username,
)

PASSWORD = "correct horse battery"  # noqa: S105 - test value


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
