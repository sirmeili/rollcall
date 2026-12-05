"""The full-run triggers in the checklist's data, each of one kind:

- `version`: a major or minor version, read from the two tags;
- `lines`: a changed line matching `match` in one of `files`. With `ignore`, the part of a line it
  matches doesn't count, so a line changed only there (a digest) fires nothing;
- `manual`: one only a person can tell, listed for the tester to check. With `files`, it is listed
  only when one of them changed.
"""

import re
from collections import Counter
from dataclasses import dataclass, field

from checklist import gitdiff
from checklist.triggers import glob

VERSION = re.compile(r"(\d+)\.(\d+)\.(\d+)(?:-rc\.\d+)?$")


class DataError(Exception):
    pass


@dataclass
class Fired:
    full_run: list[str] = field(default_factory=list)
    by_hand: list[str] = field(default_factory=list)


def check(triggers: list[dict], previous: str, candidate: str, changed: list[str]) -> Fired:
    fired = Fired()
    for trigger in triggers:
        name, kind = trigger["name"], trigger["kind"]
        if kind == "version":
            old, new = _version(previous), _version(candidate)
            if old[:2] != new[:2]:
                fired.full_run.append(f"{name}: {'.'.join(old)} to {'.'.join(new)}")
        elif kind == "lines":
            for path in _matching(trigger, changed):
                if _lines_changed(trigger, previous, candidate, path):
                    fired.full_run.append(f"{name}: {path}")
        elif kind == "manual":
            if "files" not in trigger:
                fired.by_hand.append(name)
            elif paths := _matching(trigger, changed):
                fired.by_hand.append(f"{name}: {', '.join(paths)}")
        else:
            raise DataError(f"full-run trigger {name!r} has an unknown kind, {kind!r}")
    return fired


def _version(tag: str) -> tuple[str, str, str]:
    match = VERSION.search(tag)
    if not match:
        raise DataError(f"{tag} names no version, such as v1.4.0 or v1.4.0-rc.1")
    return match[1], match[2], match[3]


def _matching(trigger: dict, changed: list[str]) -> list[str]:
    files = re.compile("|".join(f"(?:{glob(p)})" for p in trigger["files"]))
    return [path for path in changed if files.fullmatch(path)]


def _lines_changed(trigger: dict, previous: str, candidate: str, path: str) -> bool:
    match = re.compile(trigger["match"])
    ignore = re.compile(trigger["ignore"]) if "ignore" in trigger else None
    diff = gitdiff.file_diff(previous, candidate, path)

    def lines(side: list[tuple[int, str]]) -> Counter[str]:
        kept = (text for _, text in side if match.search(text))
        return Counter((ignore.sub("", text) if ignore else text).strip() for text in kept)

    return lines(diff.removed) != lines(diff.added)
