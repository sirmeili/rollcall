"""Values read from a 3MF's configs, which may be missing or not what they should be: each
reader gives None for anything it can't read."""

import math
import re

_HEX = re.compile(r"#?([0-9a-fA-F]{6})(?:[0-9a-fA-F]{2})?")


def number(value: object) -> float | None:
    """A finite, non-negative number."""
    if not isinstance(value, str):
        return None
    try:
        found = float(value)
    except ValueError:
        return None
    return found if math.isfinite(found) and found >= 0 else None


def whole(value: object) -> int | None:
    """A whole number of 1 or more."""
    if not isinstance(value, str) or not value.strip().isdecimal() or len(value) > 9:
        return None
    found = int(value)
    return found if found >= 1 else None


def color(value: object) -> str | None:
    """RRGGBB from "#RRGGBB" or "#RRGGBBAA"."""
    if not isinstance(value, str):
        return None
    found = _HEX.fullmatch(value.strip())
    return found.group(1).upper() if found else None


def text(value: object) -> str | None:
    """A non-empty string, trimmed."""
    if not isinstance(value, str):
        return None
    return value.strip() or None
