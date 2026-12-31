import gc
import socket
import weakref
from pathlib import Path

import pytest
from fastapi.testclient import TestClient
from pydantic import SecretStr
from sqlalchemy import inspect

from rollcall.app_settings.crypto import SettingsKeyError
from rollcall.config import PrinterConfig, Settings
from rollcall.db.models import Printer
from rollcall.db.schema import DatabaseNotReady
from rollcall.main import create_app


def test_startup_opens_sessions_on_the_database(db_url: str) -> None:
    app = create_app(Settings(database_url=db_url, _env_file=None))

    with TestClient(app) as client:
        assert client.get("/api/v1/printers").status_code == 401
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


def test_configured_printers_are_watched_while_the_app_runs(db_url: str) -> None:
    with socket.create_server(("127.0.0.1", 0)) as unused:
        port = unused.getsockname()[1]  # nothing listens here, so the link keeps retrying
    printer = PrinterConfig(
        name="P1S", host="127.0.0.1", port=port, serial="01P00A1", access_code="x"
    )
    app = create_app(Settings(database_url=db_url, printers=[printer], _env_file=None))

    with TestClient(app):
        manager = app.state.printers
        assert len(manager.links) == 1
        with app.state.session_factory() as session:
            assert session.query(Printer).one().serial == "01P00A1"

    assert not manager._thread.is_alive()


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
