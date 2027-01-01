import gc
import weakref
from pathlib import Path

import pytest
from fastapi.testclient import TestClient
from pydantic import SecretStr
from sqlalchemy import inspect

from rollcall.app_settings.crypto import SettingsKeyError
from rollcall.config import Settings
from rollcall.db.schema import DatabaseNotReady
from rollcall.main import create_app


def test_startup_opens_sessions_on_the_database(db_url: str) -> None:
    app = create_app(Settings(database_url=db_url, _env_file=None))

    with TestClient(app) as client:
        assert client.get("/mcp").status_code == 401
        with app.state.session_factory() as session:
            assert "spool" in inspect(session.get_bind()).get_table_names()


@pytest.mark.parametrize("old_name", [False, True], ids=["no database", "only filament.db"])
def test_a_database_the_front_door_has_not_prepared_stops_the_start(
    tmp_path: Path, db_url: str, old_name: bool
) -> None:
    (tmp_path / "test.db").rename(tmp_path / ("filament.db" if old_name else "another.db"))
    before = {path.name for path in tmp_path.iterdir()}
    app = create_app(Settings(database_url=f"sqlite:///{tmp_path / 'rollcall.db'}", _env_file=None))

    with pytest.raises(DatabaseNotReady), TestClient(app):
        pass

    assert {path.name for path in tmp_path.iterdir()} == before


def _run_and_stop(db_url: str) -> weakref.ref:
    app = create_app(Settings(database_url=db_url, _env_file=None))
    with TestClient(app), app.state.session_factory() as session:
        session.commit()
    return weakref.ref(app)


def test_a_stopped_app_is_freed(db_url: str) -> None:
    app = _run_and_stop(db_url)

    gc.collect()
    assert app() is None


def _fail_to_start(db_url: str) -> weakref.ref:
    app = create_app(
        Settings(database_url=db_url, settings_key=SecretStr("not a key"), _env_file=None)
    )
    with pytest.raises(SettingsKeyError), TestClient(app):
        pass
    return weakref.ref(app)


def test_an_app_that_fails_to_start_is_freed(db_url: str) -> None:
    app = _fail_to_start(db_url)

    gc.collect()
    assert app() is None
