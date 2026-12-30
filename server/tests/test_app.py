import gc
import socket
import weakref
from pathlib import Path

import pytest
from fastapi.testclient import TestClient
from pydantic import SecretStr
from sqlalchemy import inspect, select

from rollcall.app_settings.crypto import SettingsKeyError
from rollcall.config import PrinterConfig, Settings
from rollcall.db.engine import create_db_engine, create_session_factory
from rollcall.db.models import Printer, Product, Spool
from rollcall.db.types import utcnow
from rollcall.domain.enums import SpoolState
from rollcall.main import create_app


def test_startup_migrates_the_database_and_opens_sessions(tmp_path: Path) -> None:
    db_url = f"sqlite:///{tmp_path / 'empty.db'}"
    app = create_app(Settings(database_url=db_url, _env_file=None))

    with TestClient(app) as client:
        assert client.get("/api/v1/auth/me").status_code == 401
        with app.state.session_factory() as session:
            assert "spool" in inspect(session.get_bind()).get_table_names()


def test_an_install_from_before_the_rename_starts_with_its_spools(
    tmp_path: Path, db_url: str
) -> None:
    engine = create_db_engine(db_url)
    with create_session_factory(engine)() as session:
        product = Product(
            material_id="GFA00",
            variant_id="A00-K00",
            filament_type="PLA",
            color_rgba="000000FF",
            display_name="Black PLA Basic",
        )
        session.add(Spool(product=product, state=SpoolState.SEALED, received_at=utcnow()))
        session.commit()
    engine.dispose()
    (tmp_path / "test.db").rename(tmp_path / "filament.db")

    app = create_app(Settings(database_url=f"sqlite:///{tmp_path / 'rollcall.db'}", _env_file=None))

    with TestClient(app) as client:
        assert client.get("/api/v1/auth/me").status_code == 401
        with app.state.session_factory() as session:
            spools = session.scalars(select(Spool)).all()
            assert [s.product.display_name for s in spools] == ["Black PLA Basic"]
    assert not (tmp_path / "filament.db").exists()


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
