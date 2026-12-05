"""Matching a changed file, or a changed line of one, against a table of triggers.

A table of triggers (a section's, a step's own, the shared web code or the files that trigger
nothing) may hold:

- `kotlin`: a class's name, which covers its file in the `main`, `google` and `foss` source sets
  (`MainActivity`, `UnifiedPush*`), or a path under `android/app/src/` (`main/AndroidManifest.xml`);
- `web`: paths under `web/src/`;
- `files`: paths from the repository's root;
- `parts`: parts of a file, each `{ file, match }`: the lines matching `match`, and every line of a
  `{ … }` block that opens on one;
- `except`: a table of the same keys, naming files the table doesn't cover after all.

In a path, `*` stands for any part of one name, `**` for any number of folders, and a path ending
in `/` covers everything under it.
"""

import re
from collections.abc import Iterable

APP_SOURCE = "android/app/src/"
SOURCE_SETS = "(?:main|google|foss)"
WEB_SOURCE = "web/src/"


def glob(pattern: str) -> str:
    """A path pattern as a regular expression."""
    if pattern.endswith("/"):
        pattern += "**"
    out = []
    i = 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out.append("(?:.*/)?")
            i += 3
        elif pattern.startswith("**", i):
            out.append(".*")
            i += 2
        elif pattern[i] == "*":
            out.append("[^/]*")
            i += 1
        else:
            out.append(re.escape(pattern[i]))
            i += 1
    return "".join(out)


def kotlin(entry: str) -> str:
    if "/" in entry:
        return re.escape(APP_SOURCE) + glob(entry)
    return f"{re.escape(APP_SOURCE)}{SOURCE_SETS}/(?:.*/)?{glob(entry)}\\.(?:kt|java)"


def _path_regexes(table: dict) -> list[str]:
    regexes = [kotlin(entry) for entry in table.get("kotlin", [])]
    regexes += [re.escape(WEB_SOURCE) + glob(entry) for entry in table.get("web", [])]
    regexes += [glob(entry) for entry in table.get("files", [])]
    return regexes


def _compile(regexes: list[str]) -> re.Pattern[str] | None:
    return re.compile("|".join(f"(?:{r})" for r in regexes)) if regexes else None


class Triggers:
    """One table of triggers, or several read as one."""

    def __init__(self, *tables: dict) -> None:
        self._paths = _compile([r for table in tables for r in _path_regexes(table)])
        self._except = _compile([r for t in tables for r in _path_regexes(t.get("except", {}))])
        self.parts: dict[str, list[re.Pattern[str]]] = {}
        for table in tables:
            for part in table.get("parts", []):
                self.parts.setdefault(part["file"], []).append(re.compile(part["match"]))

    def names(self, path: str) -> bool:
        """Whether the table covers the whole file."""
        if self._except and self._except.fullmatch(path):
            return False
        return bool(self._paths and self._paths.fullmatch(path))

    def part_lines(self, path: str, text: str) -> set[int]:
        """The line numbers of `text`, the file at `path`, that the table's parts cover."""
        lines = text.splitlines()
        covered: set[int] = set()
        for match in self.parts.get(path, []):
            for i, line in enumerate(lines):
                if match.search(line):
                    covered.update(_block(lines, i))
        return covered


def _block(lines: list[str], start: int) -> Iterable[int]:
    """Line `start` (counted from 0) as a line number, and the rest of a block opening on it."""
    depth = 0
    for i in range(start, len(lines)):
        depth += lines[i].count("{") - lines[i].count("}")
        yield i + 1
        if depth <= 0:
            return
