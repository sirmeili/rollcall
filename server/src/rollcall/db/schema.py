"""Whether the database has the tables this server needs.

The Rust front door keeps the tables (`server-rs/migrations/`, ADR-0034): it makes them, or takes
over a 1.4.0 database, before it starts this server. So this server only checks, and never
changes them.
"""

import os
import sqlite3
import subprocess
from contextlib import closing
from pathlib import Path

from sqlalchemy.engine import make_url

# The last revision of the frozen Alembic history (`migrations/`), which the front door writes
# into a new database too.
LAST_REVISION = "3a7e1c5d9b42"


class DatabaseNotReady(Exception):
    """The database is missing, or its tables aren't the ones this server needs."""


def check_schema(database_url: str) -> None:
    """Raise DatabaseNotReady unless the front door has brought the database up to date.
    The database is only read."""
    if not _is_ready(database_url):
        raise DatabaseNotReady(
            f"the database {make_url(database_url).database} is not ready: start the server with"
            " its front door, `rollcall`, which makes the database or brings it up to date"
        )


def prepare_schema(database_url: str) -> None:
    """For the command line, which may be used before the server's first start: have the front
    door bring the database up to date, if it isn't. It says itself why it can't."""
    if _is_ready(database_url):
        return
    environment = {**os.environ, "DATABASE_URL": database_url}
    try:
        subprocess.run(["rollcall", "--migrate-only"], env=environment, check=True)  # noqa: S607 - on the image's PATH
    except FileNotFoundError:
        pass  # Development without the front door.
    except subprocess.CalledProcessError as error:
        raise DatabaseNotReady("the database could not be brought up to date") from error
    check_schema(database_url)


def _is_ready(database_url: str) -> bool:
    url = make_url(database_url)
    if url.get_backend_name() != "sqlite" or url.database in (None, "", ":memory:"):
        return False
    path = Path(url.database).absolute()
    if not path.exists():
        return False
    # Read only, so that a database that is refused stays as it is.
    with closing(sqlite3.connect(f"{path.as_uri()}?mode=ro", uri=True)) as database:
        try:
            revisions = database.execute("SELECT version_num FROM alembic_version").fetchall()
        except sqlite3.OperationalError:
            return False
    return revisions == [(LAST_REVISION,)]
