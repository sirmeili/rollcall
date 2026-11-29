"""The entries of a 3MF zip the parser reads, found case-insensitively by name, and the
bounds that keep a hostile file from stalling RollCall.

Only the zip's directory and the named entries are read. A name from inside the zip is never
used as a file name: entries are only ever streamed from the zip itself. Each entry is
decompressed in chunks, counting the bytes that really come out rather than trusting the
zip's header, and the clock is checked between chunks.
"""

import time
import zipfile
import zlib
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from pathlib import Path

MODEL = "3d/3dmodel.model"
MODEL_SETTINGS = "metadata/model_settings.config"
PROJECT_SETTINGS = "metadata/project_settings.config"
SLICE_INFO = "metadata/slice_info.config"
_METADATA = "metadata/"
_CONFIG = ".config"

# A zip with more entries than this can't be read.
MAX_ENTRIES = 2_000
CHUNK = 64 * 1024
# The most an entry may decompress to: the model, whose mesh is streamed past, and each
# slicer config, which is read whole.
MODEL_BYTES = 500 * 1024 * 1024
CONFIG_BYTES = 20 * 1024 * 1024
# How long the whole parse may run. Python can't stop a running thread, so the deadline is
# cooperative: whatever is still being read when it passes can't be read.
SECONDS = 5.0

# What a broken zip, or a damaged entry inside one, raises while it is read.
_BROKEN = (zipfile.BadZipFile, zlib.error, EOFError, NotImplementedError, OSError, ValueError)


class Unreadable(Exception):
    """An entry, or the whole file, can't be read."""


class Deadline:
    """When the parse must stop, on `clock` (seconds, as time.monotonic counts them)."""

    def __init__(self, clock: Callable[[], float] = time.monotonic) -> None:
        self._clock = clock
        self._at = clock() + SECONDS

    def check(self, name: str) -> None:
        """Unreadable once the deadline has passed."""
        if self._clock() >= self._at:
            raise Unreadable(name)


class Entry:
    """An entry's bytes as they decompress, at most `CHUNK` at a time; Unreadable once more
    than `cap` bytes come out, or the deadline passes."""

    def __init__(self, name: str, raw: zipfile.ZipExtFile, cap: int, deadline: Deadline) -> None:
        self._name = name
        self._raw = raw
        self._left = cap
        self._deadline = deadline

    def read(self, size: int = -1) -> bytes:
        """Up to `size` bytes (a chunk at most); b"" at the end."""
        self._deadline.check(self._name)
        wanted = CHUNK if size < 0 else min(size, CHUNK)
        try:
            chunk = self._raw.read(wanted)
        except _BROKEN as error:
            raise Unreadable(self._name) from error
        self._left -= len(chunk)
        if self._left < 0:
            raise Unreadable(self._name)
        return chunk


class Archive:
    """An open 3MF zip."""

    def __init__(self, archive: zipfile.ZipFile, deadline: Deadline) -> None:
        self._archive = archive
        self._deadline = deadline
        self._entries: dict[str, zipfile.ZipInfo] = {}
        for info in archive.infolist():
            self._entries.setdefault(info.filename.lower(), info)

    def has(self, name: str) -> bool:
        return name in self._entries

    def has_slicer_configs(self) -> bool:
        """Whether it is in Bambu Studio's layout: any `Metadata/*.config` entry."""
        return any(n.startswith(_METADATA) and n.endswith(_CONFIG) for n in self._entries)

    @contextmanager
    def stream(self, name: str, cap: int) -> Iterator[Entry]:
        """The entry's bytes as they decompress; Unreadable if there is none, it is damaged
        or too large, or the deadline passes."""
        if not self.has(name):
            raise Unreadable(name)
        try:
            raw = self._archive.open(self._entries[name])
        except _BROKEN as error:
            raise Unreadable(name) from error
        with raw:
            yield Entry(name, raw, cap, self._deadline)

    def read(self, name: str) -> bytes | None:
        """The whole of a slicer config, or None when there is none; Unreadable as `stream`
        is."""
        if not self.has(name):
            return None
        chunks = []
        with self.stream(name, CONFIG_BYTES) as entry:
            while chunk := entry.read():
                chunks.append(chunk)
        return b"".join(chunks)


@contextmanager
def opened(path: Path, deadline: Deadline) -> Iterator[Archive]:
    """The 3MF at `path`; Unreadable if it isn't a readable zip, or has too many entries."""
    try:
        archive = zipfile.ZipFile(path)
    except _BROKEN as error:
        raise Unreadable(str(path.name)) from error
    with archive:
        if len(archive.infolist()) > MAX_ENTRIES:
            raise Unreadable(str(path.name))
        yield Archive(archive, deadline)
