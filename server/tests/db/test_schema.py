"""The check that the front door has made the tables this server needs. That it makes the right
ones is tested in server-rs/tests/schema.rs."""

from pathlib import Path

import pytest

from rollcall.db.migrate import upgrade
from rollcall.db.schema import DatabaseNotReady, check_schema

EARLIER = "3e7a1c5d9b20"


def _url(path: Path) -> str:
    return f"sqlite:///{path.as_posix()}"


def test_a_migrated_database_is_ready(db_url: str) -> None:
    check_schema(db_url)


def test_a_missing_database_is_not_made(tmp_path: Path) -> None:
    with pytest.raises(DatabaseNotReady, match="missing.db is not ready"):
        check_schema(_url(tmp_path / "missing.db"))

    assert list(tmp_path.iterdir()) == []


def test_a_database_in_memory_is_not_ready() -> None:
    with pytest.raises(DatabaseNotReady):
        check_schema("sqlite://")


def test_an_empty_file_is_not_ready(tmp_path: Path) -> None:
    (tmp_path / "empty.db").touch()

    with pytest.raises(DatabaseNotReady):
        check_schema(_url(tmp_path / "empty.db"))


def test_an_earlier_schema_is_not_ready_and_not_changed(tmp_path: Path) -> None:
    path = tmp_path / "earlier.db"
    upgrade(_url(path), EARLIER)
    before = path.read_bytes()

    with pytest.raises(DatabaseNotReady):
        check_schema(_url(path))

    assert path.read_bytes() == before
