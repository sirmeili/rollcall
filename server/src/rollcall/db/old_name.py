"""The move from the database's old name: an install from before RollCall's name keeps its
data in `filament.db`, which becomes `rollcall.db` the first time a program opens it.

Only a SQLite file configured as `rollcall.db` is moved, from `filament.db` in the same
folder. A file configured by any other name, `filament.db` included, is left alone.
"""

import logging
from pathlib import Path

logger = logging.getLogger(__name__)

NEW_NAME = "rollcall.db"
OLD_NAME = "filament.db"
# SQLite's files beside a database in WAL mode: writes not yet in the main file.
SIDE_FILES = ("-wal", "-shm")


class OldDatabaseNotMoved(Exception):
    """A file of the old database couldn't be renamed: starting would open an empty one."""


def move_old_database(database: Path) -> None:
    """Rename `filament.db` beside `database` to it, when `database` is a missing
    `rollcall.db`."""
    old = database.with_name(OLD_NAME)
    if database.name != NEW_NAME or not old.exists():
        return
    if database.exists():
        logger.warning("using %s; %s is left as it was, unused", database, old)
        return
    # The main file goes last: until it moves, the next start tries the move again.
    for suffix in SIDE_FILES:
        side = old.with_name(old.name + suffix)
        if side.exists():
            _rename(side, database.with_name(database.name + suffix))
    _rename(old, database)
    logger.info("moved %s to %s", old, database)


def _rename(source: Path, target: Path) -> None:
    try:
        source.replace(target)
    except OSError as error:
        raise OldDatabaseNotMoved(f"couldn't rename {source} to {target}: {error}") from error
