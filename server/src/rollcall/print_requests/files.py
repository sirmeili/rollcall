"""The files of print requests, on the data volume: model files and photos.

They live in the request-files directory beside the database, under random names, and are
not in the nightly backups (those copy the database only). The Rust front door receives model
files and photos (`server-rs/src/print_requests/`). Here a stored 3MF is only read again, for
`rc-admin reparse-model-files`.
"""

import logging
from collections.abc import Callable
from pathlib import Path

from sqlalchemy.engine import make_url

from rollcall.print_requests.model_details import ModelDetails, read_model_details

DIRECTORY = "request-files"

logger = logging.getLogger(__name__)


def files_dir(database_url: str) -> Path:
    """The request-files directory beside a SQLite database file (in the working directory's
    data folder for an in-memory one)."""
    url = make_url(database_url)
    if url.database in (None, "", ":memory:"):
        return Path("data") / DIRECTORY
    return Path(url.database).parent / DIRECTORY


class ModelFiles:
    """The request-files directory."""

    def __init__(
        self,
        directory: Path,
        read_details: Callable[[Path], ModelDetails] = read_model_details,
    ) -> None:
        self.directory = directory
        self._read_details = read_details

    def path(self, stored_name: str) -> Path:
        return self.directory / stored_name

    def exists(self, stored_name: str | None) -> bool:
        return stored_name is not None and self.path(stored_name).is_file()

    def read_details(self, stored: str) -> ModelDetails:
        """A stored 3MF's details, read now on the calling thread, blocking it. A parser
        that fails reads as a model that can't be read."""
        try:
            return self._read_details(self.path(stored))
        except Exception:
            logger.exception("Reading a model file's details failed")
            return ModelDetails.unreadable()
