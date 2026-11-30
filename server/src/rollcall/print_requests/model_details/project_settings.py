"""`Metadata/project_settings.config` (JSON): each filament's type and color, in the order
the file numbers them."""

import json
from dataclasses import dataclass

from rollcall.print_requests.model_details.entries import PROJECT_SETTINGS, Archive, Unreadable
from rollcall.print_requests.model_details.values import color, text


@dataclass(frozen=True)
class SettingsFilament:
    type: str | None
    # RRGGBB.
    color: str | None


def _list(settings: dict[str, object], key: str) -> list[object]:
    found = settings.get(key)
    return found if isinstance(found, list) else []


def read_project_settings(archive: Archive) -> dict[int, SettingsFilament] | None:
    """Each filament by its 1-based number; None when there is none, Unreadable when it
    can't be read."""
    content = archive.read(PROJECT_SETTINGS)
    if content is None:
        return None
    try:
        settings = json.loads(content)
    # RecursionError: nested too deeply to decode.
    except (ValueError, RecursionError) as error:
        raise Unreadable(PROJECT_SETTINGS) from error
    if not isinstance(settings, dict):
        raise Unreadable(PROJECT_SETTINGS)
    types = _list(settings, "filament_type")
    colors = _list(settings, "filament_colour")
    return {
        number: SettingsFilament(
            type=text(types[number - 1]) if number <= len(types) else None,
            color=color(colors[number - 1]) if number <= len(colors) else None,
        )
        for number in range(1, max(len(types), len(colors)) + 1)
    }
