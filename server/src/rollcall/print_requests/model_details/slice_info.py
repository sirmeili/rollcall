"""`Metadata/slice_info.config`: the slicer's estimates. Its header names the slicer's
version; it has a `<plate>` only in a sliced file, each with its time, the objects on it and
the grams of each filament used."""

from dataclasses import dataclass

from rollcall.print_requests.model_details import xml
from rollcall.print_requests.model_details.entries import SLICE_INFO, Archive
from rollcall.print_requests.model_details.values import number, whole

CLIENT_VERSION = "X-BBL-Client-Version"
ORCA_VERSION = "OrcaSlicer-Version"


@dataclass(frozen=True)
class UsedFilament:
    # 1-based.
    number: int
    type: str | None
    color: str | None
    # None when it can't be read.
    grams: float | None


@dataclass(frozen=True)
class SlicedPlate:
    number: int
    seconds: int | None
    objects: list[str]
    filaments: list[UsedFilament]
    # Whether its time and each of its filaments' grams could be read.
    estimated: bool


@dataclass(frozen=True)
class SliceInfo:
    header: dict[str, str]
    plates: list[SlicedPlate]


def read_slice_info(archive: Archive) -> SliceInfo | None:
    """None when there is none; Unreadable when it can't be read."""
    content = archive.read(SLICE_INFO)
    if content is None:
        return None
    root = xml.parse(SLICE_INFO, content)
    header = {
        item.get("key", ""): item.get("value", "") for item in root.iterfind("header/header_item")
    }
    plates = [_plate(plate, position) for position, plate in enumerate(root.iterfind("plate"), 1)]
    return SliceInfo(header=header, plates=plates)


def _plate(plate: xml.Element, position: int) -> SlicedPlate:
    metadata = {m.get("key"): m.get("value") for m in plate.iterfind("metadata")}
    objects = [
        name
        for item in plate.iterfind("object")
        if (name := item.get("name")) and item.get("skipped") != "true"
    ]
    filaments = []
    entries = plate.findall("filament")
    for item in entries:
        found = whole(item.get("id"))
        if found is not None:
            filaments.append(
                UsedFilament(
                    number=found,
                    type=item.get("type"),
                    color=item.get("color"),
                    grams=number(item.get("used_g")),
                )
            )
    seconds = number(metadata.get("prediction"))
    return SlicedPlate(
        number=whole(metadata.get("index")) or position,
        seconds=None if seconds is None else round(seconds),
        objects=objects,
        filaments=filaments,
        estimated=seconds is not None
        and bool(entries)
        and len(filaments) == len(entries)
        and all(used.grams is not None for used in filaments),
    )
