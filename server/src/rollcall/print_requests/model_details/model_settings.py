"""`Metadata/model_settings.config`: in a project file, the objects and their parts, each
part's filament, and which objects are on which plate. A sliced file's lists its plates
only."""

from dataclasses import dataclass

from rollcall.print_requests.model_details import xml
from rollcall.print_requests.model_details.entries import MODEL_SETTINGS, Archive
from rollcall.print_requests.model_details.values import text, whole

# Parts that print; modifiers, negative parts and support blockers don't.
PRINTED = "normal_part"


@dataclass(frozen=True)
class SettingsPart:
    name: str
    # 1-based; the object's when the part names none.
    filament: int | None


@dataclass(frozen=True)
class SettingsObject:
    name: str
    parts: list[SettingsPart]


@dataclass(frozen=True)
class SettingsPlate:
    number: int
    objects: list[SettingsObject]


def _metadata(element: xml.Element) -> dict[str | None, str | None]:
    return {m.get("key"): m.get("value") for m in element.iterfind("metadata")}


def _object(element: xml.Element) -> SettingsObject:
    metadata = _metadata(element)
    name = text(metadata.get("name")) or ""
    filament = whole(metadata.get("extruder"))
    parts = []
    for part in element.iterfind("part"):
        if part.get("subtype", PRINTED) != PRINTED:
            continue
        found = _metadata(part)
        parts.append(
            SettingsPart(
                name=text(found.get("name")) or name,
                filament=whole(found.get("extruder")) or filament,
            )
        )
    return SettingsObject(name=name, parts=parts)


def read_model_settings(archive: Archive) -> list[SettingsPlate] | None:
    """Its plates with their objects; None when there is none, Unreadable when it can't be
    read."""
    content = archive.read(MODEL_SETTINGS)
    if content is None:
        return None
    root = xml.parse(MODEL_SETTINGS, content)
    objects = {element.get("id"): _object(element) for element in root.iterfind("object")}
    plates = []
    for position, plate in enumerate(root.iterfind("plate"), 1):
        # An object with several instances on the plate is listed once.
        ids = dict.fromkeys(_metadata(i).get("object_id") for i in plate.iterfind("model_instance"))
        on_plate = [objects[i] for i in ids if i in objects]
        number = whole(_metadata(plate).get("plater_id")) or position
        plates.append(SettingsPlate(number=number, objects=on_plate))
    return plates
