"""Dependency files whose change touches only dev dependencies, which triggers no section.

- `web/package.json`: only `devDependencies`;
- `web/package-lock.json`: only packages marked `"dev": true`, which npm leaves unmarked when
  runtime code uses them too.

A package that both runtime and dev code use counts as runtime. A file that doesn't parse counts as
a runtime change.
"""

import json
from collections.abc import Callable


def watches(path: str) -> bool:
    """Whether `path` is a dependency file whose change may touch only dev dependencies."""
    return path in _CHECKS


def dev_only(path: str, old: str, new: str) -> bool:
    """Whether the change to the file at `path`, from `old` to `new`, touches only dev deps."""
    check = _CHECKS.get(path)
    if check is None:
        return False
    try:
        return check(old, new)
    except (ValueError, KeyError, TypeError):
        return False


def _package_json(old: str, new: str) -> bool:
    before, after = json.loads(old), json.loads(new)
    if _without(before, "devDependencies") != _without(after, "devDependencies"):
        return False
    old_dev, new_dev = before.get("devDependencies", {}), after.get("devDependencies", {})
    changed = {
        name for name in old_dev.keys() | new_dev.keys() if old_dev.get(name) != new_dev.get(name)
    }
    runtime = before.get("dependencies", {}).keys() | after.get("dependencies", {}).keys()
    return not changed & runtime


def _package_lock(old: str, new: str) -> bool:
    before, after = json.loads(old), json.loads(new)
    if _without(before, "packages") != _without(after, "packages"):
        return False
    old_packages, new_packages = before["packages"], after["packages"]
    for key in old_packages.keys() | new_packages.keys():
        old_entry, new_entry = old_packages.get(key), new_packages.get(key)
        if key == "":  # The project itself.
            if _without(old_entry, "devDependencies") != _without(new_entry, "devDependencies"):
                return False
        elif old_entry != new_entry:
            if not all(e.get("dev") is True for e in (old_entry, new_entry) if e is not None):
                return False
    return True


def _without(table: dict, *keys: str) -> dict:
    return {key: value for key, value in table.items() if key not in keys}


_CHECKS: dict[str, Callable[[str, str], bool]] = {
    "web/package.json": _package_json,
    "web/package-lock.json": _package_lock,
}
