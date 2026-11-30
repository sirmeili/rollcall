import logging
import re
import shutil
import sqlite3
from pathlib import Path

import pytest
from sqlalchemy import Engine, text

from rollcall.db.engine import BUSY_TIMEOUT_MS, create_db_engine
from rollcall.db.old_name import OldDatabaseNotMoved


def _pragma(engine: Engine, name: str) -> object:
    with engine.connect() as connection:
        return connection.execute(text(f"PRAGMA {name}")).scalar()


def test_file_database_uses_wal_foreign_keys_and_busy_timeout(tmp_path: Path) -> None:
    engine = create_db_engine(f"sqlite:///{tmp_path / 'a.db'}")

    assert _pragma(engine, "journal_mode") == "wal"
    assert _pragma(engine, "foreign_keys") == 1
    assert _pragma(engine, "busy_timeout") == BUSY_TIMEOUT_MS
    engine.dispose()


def test_missing_database_folder_is_created(tmp_path: Path) -> None:
    path = tmp_path / "nested" / "folder" / "a.db"

    engine = create_db_engine(f"sqlite:///{path}")
    with engine.connect():
        pass

    assert path.exists()
    engine.dispose()


def test_in_memory_database_skips_wal_but_enforces_foreign_keys() -> None:
    engine = create_db_engine("sqlite://")

    assert _pragma(engine, "journal_mode") == "memory"
    assert _pragma(engine, "foreign_keys") == 1
    engine.dispose()


# --- The move from filament.db --------------------------------------------------------------


def _old_database(path: Path, name: str = "kept") -> Path:
    """A SQLite file holding one spool row named `name`."""
    db = sqlite3.connect(path)
    try:
        db.execute("CREATE TABLE spool (name TEXT)")
        db.execute("INSERT INTO spool VALUES (?)", (name,))
        db.commit()
    finally:
        db.close()
    return path


def _spool_names(engine: Engine) -> list[str]:
    with engine.connect() as connection:
        names = [row[0] for row in connection.execute(text("SELECT name FROM spool"))]
    engine.dispose()
    return names


def test_an_old_filament_db_becomes_rollcall_db_with_its_data(tmp_path: Path) -> None:
    _old_database(tmp_path / "filament.db")

    engine = create_db_engine(f"sqlite:///{tmp_path / 'rollcall.db'}")

    assert _spool_names(engine) == ["kept"]
    assert not (tmp_path / "filament.db").exists()


def test_the_wal_and_shm_files_move_with_it(tmp_path: Path) -> None:
    # A server stopped before its last writes reached the main file: they are in the WAL.
    live = tmp_path / "live"
    live.mkdir()
    db = sqlite3.connect(live / "filament.db")
    try:
        db.execute("PRAGMA journal_mode=WAL")
        db.execute("PRAGMA wal_autocheckpoint=0")
        db.execute("CREATE TABLE spool (name TEXT)")
        db.execute("INSERT INTO spool VALUES ('only in the wal')")
        db.commit()
        for path in live.iterdir():
            shutil.copyfile(path, tmp_path / path.name)
    finally:
        db.close()
    assert {p.name for p in tmp_path.glob("filament.db*")} == {
        "filament.db",
        "filament.db-wal",
        "filament.db-shm",
    }

    engine = create_db_engine(f"sqlite:///{tmp_path / 'rollcall.db'}")

    assert not list(tmp_path.glob("filament.db*"))
    assert _spool_names(engine) == ["only in the wal"]


def test_with_both_files_rollcall_db_is_used_and_filament_db_kept_with_a_warning(
    tmp_path: Path, caplog: pytest.LogCaptureFixture
) -> None:
    old = _old_database(tmp_path / "filament.db", "old")
    new = _old_database(tmp_path / "rollcall.db", "new")
    before = old.read_bytes()

    with caplog.at_level(logging.WARNING):
        engine = create_db_engine(f"sqlite:///{new}")

    assert _spool_names(engine) == ["new"]
    assert old.read_bytes() == before
    [warning] = [r for r in caplog.records if r.levelno == logging.WARNING]
    assert str(old) in warning.getMessage()
    assert str(new) in warning.getMessage()


def test_a_failed_rename_stops_with_the_file_named_and_opens_no_empty_database(
    tmp_path: Path,
) -> None:
    old = _old_database(tmp_path / "filament.db")
    (tmp_path / "filament.db-wal").write_bytes(b"")
    # Something already in the way of the WAL's new name, that a file can't replace.
    blocker = tmp_path / "rollcall.db-wal"
    blocker.mkdir()
    (blocker / "inside").write_text("x")

    with pytest.raises(OldDatabaseNotMoved, match=re.escape(str(tmp_path / "filament.db-wal"))):
        create_db_engine(f"sqlite:///{tmp_path / 'rollcall.db'}")

    assert old.exists()
    assert not (tmp_path / "rollcall.db").exists()


@pytest.mark.parametrize("configured", ["filament.db", "other.db"])
def test_a_database_configured_by_another_name_moves_nothing(
    tmp_path: Path, configured: str
) -> None:
    _old_database(tmp_path / "filament.db")

    engine = create_db_engine(f"sqlite:///{tmp_path / configured}")
    with engine.connect():
        pass
    engine.dispose()

    assert (tmp_path / "filament.db").exists()
    assert not (tmp_path / "rollcall.db").exists()


@pytest.mark.parametrize(
    "url",
    [
        "sqlite://",
        "sqlite:///:memory:",
        # Not SQLite; no driver is installed, so making the engine fails, after the move would.
        "postgresql:///rollcall.db",
    ],
)
def test_in_memory_and_other_databases_move_nothing(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, url: str
) -> None:
    monkeypatch.chdir(tmp_path)
    _old_database(tmp_path / "filament.db")

    try:
        create_db_engine(url).dispose()
    except ModuleNotFoundError:
        assert url.startswith("postgresql")

    assert (tmp_path / "filament.db").exists()
    assert not (tmp_path / "rollcall.db").exists()
