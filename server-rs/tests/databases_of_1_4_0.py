"""Databases as release 1.4.0 left them, for tests/schema.rs. The Python server's migrations and
code, unchanged since that release, make them. tests/prepare-python-server.sh runs this once:

    python tests/databases_of_1_4_0.py <folder>

empty.db    a new install
filled.db   the same, with values of every kind the server stores
earlier.db  a release before 1.4.0: every migration but the last
"""

import base64
import shutil
import sqlite3
import sys
from datetime import UTC, datetime
from pathlib import Path

from alembic.script import ScriptDirectory
from sqlalchemy.orm import Session

from rollcall.app_settings.crypto import SecretBox
from rollcall.app_settings.store import SettingsStore
from rollcall.config import Settings
from rollcall.db.engine import create_db_engine, create_session_factory
from rollcall.db.migrate import alembic_config, upgrade
from rollcall.db.models import Product
from rollcall.domain.enums import EventType, Role
from rollcall.push.keys import vapid_keys
from rollcall.services.accounts import create_user
from rollcall.services.edits import add_placeholder, record_action

# In tests/schema.rs too.
SETTINGS_KEY = base64.b64encode(b"the settings key of a 1.4.0 test").decode()
PASSWORD = "correct horse battery"  # noqa: S105 - test value
SMTP_PASSWORD = "a sealed password"  # noqa: S105 - test value


def url(database: Path) -> str:
    return f"sqlite:///{database}"


def add_stock(session: Session) -> None:
    """A sealed spool and an open one, with times to the microsecond and to the second."""
    received = datetime(2026, 11, 1, 9, 30, 15, 123456, tzinfo=UTC)
    opened = datetime(2026, 11, 2, 8, 0, tzinfo=UTC)
    black = Product(
        material_id="GFA00",
        variant_id="A00-K00",
        filament_type="PLA",
        color_rgba="000000FF",
        display_name="Schwarz — PLA 黒",
        created_at=received,
    )
    add_placeholder(session, black, received, user_id=None, location="Shelf A")
    spool = add_placeholder(session, black, received, user_id=None, location=None)
    record_action(session, spool, EventType.OPENED, opened, user_id=None)
    spool.remaining_pct = 12


def fill(database: Path) -> None:
    engine = create_db_engine(url(database))
    sessions = create_session_factory(engine)
    with sessions() as session:
        create_user(session, "frank", PASSWORD, Role.ADMIN)
        add_stock(session)
        session.commit()
    box = SecretBox(base64.b64decode(SETTINGS_KEY))
    settings = SettingsStore(Settings(database_url=url(database), _env_file=None), sessions, box)
    settings.save({"smtp_host": "smtp.example.com", "smtp_password": SMTP_PASSWORD})
    vapid_keys(sessions, box)
    engine.dispose()


def main(folder: Path) -> None:
    folder.mkdir(parents=True)
    upgrade(url(folder / "empty.db"))
    shutil.copyfile(folder / "empty.db", folder / "filled.db")
    fill(folder / "filled.db")
    history = ScriptDirectory.from_config(alembic_config(""))
    last = history.get_revision("head")
    upgrade(url(folder / "earlier.db"), last.down_revision)
    # Each is one whole file, so that a test can copy it.
    for database in folder.glob("*.db"):
        with sqlite3.connect(database) as connection:
            connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        connection.close()
    assert not list(folder.glob("*-wal"))  # noqa: S101


if __name__ == "__main__":
    main(Path(sys.argv[1]))
