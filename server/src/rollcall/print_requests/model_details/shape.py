"""A 3MF's details as RollCall keeps them: the `model_details` JSON of an upload and of a
request, and the upload response's `details`. The Rust front door reads the files
(`server-rs/src/print_requests/model_reader/`)."""

from dataclasses import asdict, dataclass, field
from typing import Any

# Raised when what the parser reads changes, so files read by an older parser can be found
# and read again.
PARSER_VERSION = 1


@dataclass(frozen=True)
class Slicer:
    name: str
    version: str | None


@dataclass(frozen=True)
class Plate:
    # 1-based, as the slicer numbers it.
    number: int
    # The slicer's time estimate and grams for this plate; None when the file isn't sliced.
    seconds: int | None
    grams: int | None
    # The objects printed on it.
    objects: list[str]


@dataclass(frozen=True)
class ModelFilament:
    # The filament's 1-based number in the file.
    number: int
    type: str | None
    # RRGGBB.
    color: str | None
    # Its grams on each plate rounded up to a whole gram, then added up; None when the file
    # isn't sliced.
    grams: int | None


@dataclass(frozen=True)
class Part:
    name: str
    plate: int
    # The number of the model filament it prints in.
    model_filament: int


@dataclass(frozen=True)
class ModelDetails:
    slicer: Slicer | None
    # Sliced: the slicer's estimates of grams and time are in the file.
    sliced: bool
    plates: list[Plate]
    model_filaments: list[ModelFilament]
    # A project file's parts; a sliced file doesn't say which filament each part uses, so
    # it has none.
    parts: list[Part]
    warnings: list[str] = field(default_factory=list)
    parser_version: int = PARSER_VERSION

    def as_json(self) -> dict[str, Any]:
        return asdict(self)

    @classmethod
    def from_json(cls, stored: dict[str, Any] | None) -> "ModelDetails | None":
        """Stored details (`as_json()`) read back; None when there are none: no file, an
        STL, or a request saved before details were read."""
        if stored is None:
            return None
        slicer = stored["slicer"]
        return cls(
            slicer=None if slicer is None else Slicer(**slicer),
            sliced=stored["sliced"],
            plates=[Plate(**plate) for plate in stored["plates"]],
            model_filaments=[ModelFilament(**found) for found in stored["model_filaments"]],
            parts=[Part(**part) for part in stored["parts"]],
            warnings=stored["warnings"],
            parser_version=stored["parser_version"],
        )

    def grams_of(self, number: int | None) -> int | None:
        """Model filament `number`'s grams, or None: no number, not in the file, or no grams
        (a project file)."""
        for found in self.model_filaments:
            if found.number == number:
                return found.grams
        return None
