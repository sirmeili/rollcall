"""The check that the front door has made the tables this server needs. That it makes the right
ones is tested in server-rs/tests/schema.rs."""

import os
import sqlite3
import subprocess
from pathlib import Path

import pytest

from rollcall.admin_cli import main
from rollcall.config import Settings
from rollcall.db.migrate import upgrade
from rollcall.db.schema import DatabaseNotReady, check_schema

EARLIER = "3e7a1c5d9b20"
PASSWORD = "correct horse battery"  # noqa: S105 - test value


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


# --- rc-admin, which may be used before the server's first start ----------------------------


class FrontDoor:
    """In place of `rollcall --migrate-only`: makes the database, or fails."""

    def __init__(self, template: Path) -> None:
        self.template = template
        self.runs: list[list[str]] = []
        self.fails: Exception | None = None

    def run(self, command: list[str], *, env: dict[str, str], check: bool) -> None:
        self.runs.append(command)
        if self.fails:
            raise self.fails
        assert check
        assert env.keys() >= os.environ.keys()
        path = Path(env["DATABASE_URL"].removeprefix("sqlite:///"))
        path.write_bytes(self.template.read_bytes())


@pytest.fixture
def front_door(monkeypatch: pytest.MonkeyPatch, migrated_template: Path) -> FrontDoor:
    front_door = FrontDoor(migrated_template)
    monkeypatch.setattr(subprocess, "run", front_door.run)
    return front_door


def _create_user(url: str) -> int:
    settings = Settings(database_url=url, _env_file=None)
    return main(["create-user", "frank"], prompt=lambda _: PASSWORD, settings=settings)


def test_rc_admin_has_the_front_door_make_a_new_database(
    tmp_path: Path, front_door: FrontDoor
) -> None:
    path = tmp_path / "new.db"

    assert _create_user(_url(path)) == 0

    assert front_door.runs == [["rollcall", "--migrate-only"]]
    with sqlite3.connect(path) as db:
        assert db.execute("SELECT username FROM user").fetchall() == [("frank",)]
    db.close()


def test_rc_admin_leaves_the_front_door_alone_when_the_database_is_ready(
    db_url: str, front_door: FrontDoor
) -> None:
    assert _create_user(db_url) == 0

    assert front_door.runs == []


@pytest.mark.parametrize(
    ("failure", "message"),
    [
        (subprocess.CalledProcessError(1, "rollcall"), "could not be brought up to date"),
        (FileNotFoundError("rollcall"), "new.db is not ready: start the server"),
    ],
    ids=["it refuses the database", "it isn't installed"],
)
@pytest.mark.parametrize("command", [["create-user", "frank"], ["reparse-model-files"]])
def test_rc_admin_stops_when_the_front_door_cannot(
    tmp_path: Path,
    front_door: FrontDoor,
    capsys: pytest.CaptureFixture[str],
    failure: Exception,
    message: str,
    command: list[str],
) -> None:
    front_door.fails = failure
    settings = Settings(database_url=_url(tmp_path / "new.db"), _env_file=None)

    assert main(command, prompt=lambda _: PASSWORD, settings=settings) == 1

    error = capsys.readouterr().err
    assert error.startswith("rc-admin: ")
    assert message in error
    assert not (tmp_path / "new.db").exists()
