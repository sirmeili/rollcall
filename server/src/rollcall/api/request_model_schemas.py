"""What RollCall read from a request's 3MF, as the request routes show it."""

from uuid import UUID

from pydantic import BaseModel

from rollcall.domain.enums import ModelFileKind


class ModelFileOut(BaseModel):
    name: str
    size: int
    kind: ModelFileKind
    # Not on disk (say, after restoring onto a fresh volume): it can't be downloaded.
    missing: bool


class SlicerOut(BaseModel):
    name: str
    version: str | None


class PlateOut(BaseModel):
    # 1-based, as the slicer numbers it.
    number: int
    # The slicer's estimates for this plate; null when the file isn't sliced.
    seconds: int | None
    grams: int | None
    # The objects printed on it.
    objects: list[str]


class ModelFilamentOut(BaseModel):
    # Its 1-based number in the file.
    number: int
    type: str | None
    # RRGGBB.
    color: str | None
    # Its grams on each plate rounded up to a whole gram, then added up; null when the file
    # isn't sliced.
    grams: int | None
    # The in-stock products closest to its color, as the Catalog page finds similar colors,
    # closest first; worked out now, and empty with no color.
    similar: list["SimilarOut"] = []


class PartOut(BaseModel):
    name: str
    plate: int
    # The number of the model filament it prints in.
    model_filament: int


class ModelDetailsOut(BaseModel):
    """What RollCall read from a 3MF when it was uploaded."""

    # Which parser read it.
    parser_version: int
    slicer: SlicerOut | None
    # The slicer's estimates of grams and time are in the file.
    sliced: bool
    plates: list[PlateOut]
    # Only the filaments the model uses.
    model_filaments: list[ModelFilamentOut]
    # A project file's parts; a sliced file has none.
    parts: list[PartOut]
    # What couldn't be read, or isn't in the file.
    warnings: list[str]


class UploadOut(BaseModel):
    id: UUID
    name: str
    size: int
    kind: ModelFileKind
    # A 3MF's details; null for an STL. A 3MF whose model can't be read has just a warning.
    details: ModelDetailsOut | None


class SimilarOut(BaseModel):
    product_id: int
    name: str
    hex: str
    material: str
    delta_e: float
    sealed: int
    open: int
    different_material: bool
