"""Reading a 3MF's details from what it contains, not from which slicer wrote it: a file in
Bambu Studio's layout (any `Metadata/*.config`), which covers OrcaSlicer and other forks,
gives its plates, model filaments and parts; any other 3MF gives its objects only."""

import math
import re
from collections.abc import Callable
from pathlib import Path

from rollcall.print_requests.model_details.entries import Archive, Unreadable, opened
from rollcall.print_requests.model_details.model import APPLICATION, ORCA, Model, read_model
from rollcall.print_requests.model_details.model_settings import (
    SettingsPlate,
    read_model_settings,
)
from rollcall.print_requests.model_details.project_settings import (
    ProjectFilament,
    read_project_settings,
)
from rollcall.print_requests.model_details.shape import (
    NOT_SLICED,
    ModelDetails,
    ModelFilament,
    Part,
    Plate,
    Slicer,
)
from rollcall.print_requests.model_details.slice_info import (
    CLIENT_VERSION,
    ORCA_VERSION,
    SliceInfo,
    read_slice_info,
)
from rollcall.print_requests.model_details.values import color, text

BAMBU_STUDIO = "BambuStudio"
_NAME_AND_VERSION = re.compile(r"(.+?)[-\s]v?(\d[^\s]*)")


def read_model_details(path: Path) -> ModelDetails | None:
    """The details of the 3MF at `path`; None when they can't be read at all. Blocking:
    run it off the event loop."""
    try:
        with opened(path) as archive:
            return _details(archive)
    except Unreadable:
        return None


def _details(archive: Archive) -> ModelDetails:
    model = read_model(archive)
    if not archive.has_slicer_configs():
        plates = [Plate(1, None, None, model.objects)] if model.objects else []
        return ModelDetails(_slicer(model, None), False, plates, [], [])
    slice_info = _optional(read_slice_info, archive)
    project = _optional(read_project_settings, archive) or {}
    slicer = _slicer(model, slice_info)
    if slice_info is not None and slice_info.plates:
        return _sliced(slicer, slice_info, project)
    settings = _optional(read_model_settings, archive) or []
    return _project(slicer, settings, project)


def _optional[T](read: Callable[[Archive], T | None], archive: Archive) -> T | None:
    # A missing or unreadable piece is left out.
    try:
        return read(archive)
    except Unreadable:
        return None


def _slicer(model: Model, slice_info: SliceInfo | None) -> Slicer | None:
    header = slice_info.header if slice_info is not None else {}
    orca = text(model.metadata.get(ORCA)) or text(header.get(ORCA_VERSION))
    if orca:
        return Slicer(name="OrcaSlicer", version=orca)
    application = text(model.metadata.get(APPLICATION))
    if application:
        found = _NAME_AND_VERSION.fullmatch(application)
        if found:
            return Slicer(name=found.group(1), version=found.group(2))
        return Slicer(name=application, version=None)
    client = text(header.get(CLIENT_VERSION))
    if client:
        return Slicer(name=BAMBU_STUDIO, version=client)
    return None


def _sliced(
    slicer: Slicer | None, slice_info: SliceInfo, project: dict[int, ProjectFilament]
) -> ModelDetails:
    plates = []
    grams: dict[int, int] = {}
    shown: dict[int, tuple[str | None, str | None]] = {}
    for plate in slice_info.plates:
        on_plate = 0
        for used in plate.filaments:
            rounded = math.ceil(used.grams)
            on_plate += rounded
            grams[used.number] = grams.get(used.number, 0) + rounded
            shown.setdefault(used.number, (text(used.type), color(used.color)))
        plates.append(Plate(plate.number, plate.seconds, on_plate, plate.objects))
    filaments = [
        _filament(number, shown[number], project.get(number), grams[number])
        for number in sorted(grams)
    ]
    return ModelDetails(slicer, True, plates, filaments, [])


def _project(
    slicer: Slicer | None, settings: list[SettingsPlate], project: dict[int, ProjectFilament]
) -> ModelDetails:
    plates = []
    parts = []
    for plate in settings:
        plates.append(Plate(plate.number, None, None, [o.name for o in plate.objects if o.name]))
        for found in plate.objects:
            parts.extend(
                Part(part.name, plate.number, part.filament)
                for part in found.parts
                if part.filament is not None
            )
    used = sorted({part.model_filament for part in parts})
    filaments = [_filament(number, (None, None), project.get(number), None) for number in used]
    return ModelDetails(slicer, False, plates, filaments, parts, [NOT_SLICED])


def _filament(
    number: int,
    own: tuple[str | None, str | None],
    project: ProjectFilament | None,
    grams: int | None,
) -> ModelFilament:
    """Type and color from the slicer's estimates when there, else from the project."""
    kind, hexes = own
    if project is not None:
        kind = kind or project.type
        hexes = hexes or project.color
    return ModelFilament(number=number, type=kind, color=hexes, grams=grams)
