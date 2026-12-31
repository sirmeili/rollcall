"""The files of print requests, on the data volume: model files and photos.

They live in the request-files directory beside the database, under random names, and are
not in the nightly backups (those copy the database only). The Rust front door receives,
sends and reads them (`server-rs/src/print_requests/`). Here a request's detail only says
whether its model file is missing.
"""

from pathlib import Path

from sqlalchemy.engine import make_url

DIRECTORY = "request-files"


def files_dir(database_url: str) -> Path:
    """The request-files directory beside a SQLite database file (in the working directory's
    data folder for an in-memory one)."""
    url = make_url(database_url)
    if url.database in (None, "", ":memory:"):
        return Path("data") / DIRECTORY
    return Path(url.database).parent / DIRECTORY


class ModelFiles:
    """The request-files directory."""

    def __init__(self, directory: Path) -> None:
        self.directory = directory

    def path(self, stored_name: str) -> Path:
        return self.directory / stored_name

    def exists(self, stored_name: str | None) -> bool:
        return stored_name is not None and self.path(stored_name).is_file()
