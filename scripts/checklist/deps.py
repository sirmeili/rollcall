"""Dependency files whose change touches only dev dependencies, which triggers no section.

- `web/package.json`: only `devDependencies`;
- `web/package-lock.json`: only packages marked `"dev": true`, which npm leaves unmarked when
  runtime code uses them too;
- `server/uv.lock`: only packages outside what the server's runtime dependencies pull in.

A package that both runtime and dev code use counts as runtime. A file that doesn't parse counts as
a runtime change.
"""

import json
import tomllib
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


def _uv_lock(old: str, new: str) -> bool:
    before, after = tomllib.loads(old), tomllib.loads(new)
    if _without(before, "package") != _without(after, "package"):
        return False
    old_packages, new_packages = _by_name(before), _by_name(after)
    runtime = _uv_runtime(old_packages) | _uv_runtime(new_packages)
    for name in old_packages.keys() | new_packages.keys():
        old_entries, new_entries = old_packages.get(name, []), new_packages.get(name, [])
        if _is_project(old_entries) or _is_project(new_entries):
            if [_uv_project(e) for e in old_entries] != [_uv_project(e) for e in new_entries]:
                return False
        elif old_entries != new_entries and name in runtime:
            return False
    return True


def _by_name(lock: dict) -> dict[str, list[dict]]:
    packages: dict[str, list[dict]] = {}
    for package in lock.get("package", []):
        packages.setdefault(package["name"], []).append(package)
    return packages


def _is_project(entries: list[dict]) -> bool:
    """Whether these are the lockfile's own project, the one installed from its folder."""
    return any(
        e.get("source", {}).get("editable") == "." or e.get("source", {}).get("virtual") == "."
        for e in entries
    )


def _uv_project(entry: dict) -> dict:
    """The project's entry without its dev dependencies."""
    metadata = _without(entry.get("metadata", {}), "requires-dev")
    return {**_without(entry, "dev-dependencies", "metadata"), "metadata": metadata}


def _uv_runtime(packages: dict[str, list[dict]]) -> set[str]:
    """The names of the packages the project's runtime dependencies pull in, extras included."""
    project = [e for entries in packages.values() if _is_project(entries) for e in entries]
    todo = [key for entry in project for key in _uv_keys(entry.get("dependencies", []))]
    seen: set[tuple[str, str | None]] = set()
    while todo:
        key = todo.pop()
        if key in seen:
            continue
        seen.add(key)
        name, extra = key
        for entry in packages.get(name, []):
            if extra is None:
                todo += _uv_keys(entry.get("dependencies", []))
            else:
                todo += _uv_keys(entry.get("optional-dependencies", {}).get(extra, []))
    return {name for name, _ in seen}


def _uv_keys(deps: list[dict]) -> list[tuple[str, str | None]]:
    """Each dependency as (name, None), and (name, extra) for each extra it asks for."""
    keys: list[tuple[str, str | None]] = []
    for dep in deps:
        keys += [(dep["name"], None), *((dep["name"], extra) for extra in dep.get("extra", []))]
    return keys


def _without(table: dict, *keys: str) -> dict:
    return {key: value for key, value in table.items() if key not in keys}


_CHECKS: dict[str, Callable[[str, str], bool]] = {
    "web/package.json": _package_json,
    "web/package-lock.json": _package_lock,
    "server/uv.lock": _uv_lock,
}
