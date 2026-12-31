"""A 3MF model file's details, as they are stored: its slicer, plates, model filaments and
parts (#79). The Rust front door reads them from the file (`server-rs/src/print_requests/`)."""

from rollcall.print_requests.model_details.shape import (
    PARSER_VERSION,
    ModelDetails,
    ModelFilament,
    Part,
    Plate,
    Slicer,
)

__all__ = [
    "PARSER_VERSION",
    "ModelDetails",
    "ModelFilament",
    "Part",
    "Plate",
    "Slicer",
]
