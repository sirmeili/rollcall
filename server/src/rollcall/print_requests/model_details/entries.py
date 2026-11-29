"""The entries of a 3MF zip the parser reads, found case-insensitively by name.

Only the zip's directory and the named entries are read. A name from inside the zip is never
used as a file name: entries are only ever streamed from the zip itself.
"""

import zipfile
import zlib
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import IO

MODEL = "3d/3dmodel.model"
MODEL_SETTINGS = "metadata/model_settings.config"
PROJECT_SETTINGS = "metadata/project_settings.config"
SLICE_INFO = "metadata/slice_info.config"
_METADATA = "metadata/"
_CONFIG = ".config"

# What a broken zip, or a damaged entry inside one, raises while it is read.
_BROKEN = (zipfile.BadZipFile, zlib.error, EOFError, NotImplementedError, OSError, ValueError)


class Unreadable(Exception):
    """An entry, or the whole file, can't be read."""


class Archive:
    """An open 3MF zip."""

    def __init__(self, archive: zipfile.ZipFile) -> None:
        self._archive = archive
        self._entries: dict[str, zipfile.ZipInfo] = {}
        for info in archive.infolist():
            self._entries.setdefault(info.filename.lower(), info)

    def has(self, name: str) -> bool:
        return name in self._entries

    def has_slicer_configs(self) -> bool:
        """Whether it is in Bambu Studio's layout: any `Metadata/*.config` entry."""
        return any(n.startswith(_METADATA) and n.endswith(_CONFIG) for n in self._entries)

    @contextmanager
    def stream(self, name: str) -> Iterator[IO[bytes]]:
        """The entry's bytes as they decompress; Unreadable if it is damaged, whether that
        shows on opening it or while reading it."""
        try:
            with self._archive.open(self._entries[name]) as raw:
                yield raw
        except _BROKEN as error:
            raise Unreadable(name) from error

    def read(self, name: str) -> bytes | None:
        """The whole entry, or None when there is none; Unreadable if it is damaged."""
        if not self.has(name):
            return None
        with self.stream(name) as raw:
            return raw.read()


@contextmanager
def opened(path: Path) -> Iterator[Archive]:
    """The 3MF at `path`; Unreadable if it isn't a readable zip."""
    try:
        archive = zipfile.ZipFile(path)
    except _BROKEN as error:
        raise Unreadable(str(path.name)) from error
    with archive:
        yield Archive(archive)
