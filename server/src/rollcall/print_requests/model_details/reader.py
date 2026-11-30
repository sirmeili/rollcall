"""Reading a 3MF's details from what it contains, not from which slicer wrote it: a file in
Bambu Studio's layout (any `Metadata/*.config`), which covers OrcaSlicer and other forks,
gives its plates, model filaments and parts; any other 3MF gives its objects only."""

import math
import re
import time
from collections.abc import Callable
from dataclasses import replace
from pathlib import Path

from rollcall.print_requests.model_details.entries import Archive, Deadline, Unreadable, opened
from rollcall.print_requests.model_details.model import APPLICATION, ORCA, Model, read_model
from rollcall.print_requests.model_details.model_settings import (
    SettingsPlate,
    read_model_settings,
)
from rollcall.print_requests.model_details.project_settings import (
    SettingsFilament,
    read_project_settings,
)
from rollcall.print_requests.model_details.shape import (
    NO_ESTIMATES,
    NO_FILAMENTS,
    NO_PARTS,
    NO_SLICER_DETAILS,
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


def read_model_details(path: Path, clock: Callable[[], float] = time.monotonic) -> ModelDetails:
    """The details of the 3MF at `path`. When its model can't be read, its details are just
    the one warning. Blocking, for up to the parse's deadline on `clock`: run it off the
    event loop."""
    try:
        with opened(path, Deadline(clock)) as archive:
            return _details(archive)
    except Unreadable:
        return ModelDetails.unreadable()


def _details(archive: Archive) -> ModelDetails:
    model = read_model(archive)
    if not archive.has_slicer_configs():
        plates = [Plate(1, None, None, model.objects)] if model.objects else []
        return ModelDetails(_slicer(model, None), False, plates, [], [], [NO_SLICER_DETAILS])
    warnings = []
    try:
        slice_info = read_slice_info(archive)
    except Unreadable:
        slice_info = None
        warnings.append(NO_ESTIMATES)
    project = _optional(read_project_settings, archive) or {}
    slicer = _slicer(model, slice_info)
    if slice_info is not None and slice_info.plates:
        details = _sliced(slicer, slice_info, project)
        if not all(plate.estimated for plate in slice_info.plates):
            warnings.append(NO_ESTIMATES)
    else:
        if not warnings:
            # No slice_info, or one with no plates: not an unreadable one.
            warnings.append(NOT_SLICED)
        settings = _optional(read_model_settings, archive)
        if settings is None:
            warnings.append(NO_PARTS)
        details = _project(slicer, settings or [], project)
    if not details.model_filaments:
        warnings.append(NO_FILAMENTS)
    return replace(details, warnings=warnings)


def _optional[T](read: Callable[[Archive], T | None], archive: Archive) -> T | None:
    # A missing or unreadable piece is left out; None either way.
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
    slicer: Slicer | None, slice_info: SliceInfo, project: dict[int, SettingsFilament]
) -> ModelDetails:
    plates = []
    # None once any plate's grams for that filament can't be read.
    grams: dict[int, int | None] = {}
    estimated: dict[int, SettingsFilament] = {}
    for plate in slice_info.plates:
        on_plate = 0
        for used in plate.filaments:
            rounded = None if used.grams is None else math.ceil(used.grams)
            on_plate += rounded or 0
            so_far = grams.get(used.number, 0)
            grams[used.number] = None if rounded is None or so_far is None else so_far + rounded
            estimated.setdefault(used.number, SettingsFilament(text(used.type), color(used.color)))
        plates.append(Plate(plate.number, plate.seconds, on_plate, plate.objects))
    filaments = [
        _filament(number, estimated[number], project.get(number), grams[number])
        for number in sorted(grams)
    ]
    return ModelDetails(slicer, True, plates, filaments, [])


def _project(
    slicer: Slicer | None, settings: list[SettingsPlate], project: dict[int, SettingsFilament]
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
    unknown = SettingsFilament(None, None)
    filaments = [_filament(number, unknown, project.get(number), None) for number in used]
    return ModelDetails(slicer, False, plates, filaments, parts)


def _filament(
    number: int,
    estimated: SettingsFilament,
    project: SettingsFilament | None,
    grams: int | None,
) -> ModelFilament:
    """Type and color from the slicer's estimates when there, else from the project."""
    filament_type = estimated.type or (project.type if project else None)
    filament_color = estimated.color or (project.color if project else None)
    return ModelFilament(number=number, type=filament_type, color=filament_color, grams=grams)
