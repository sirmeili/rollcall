"""Reading a 3MF model file's details: its slicer, plates, model filaments and parts (#79).

Only the zip's directory and a few small entries are read, through defusedxml; meshes are
streamed past. The parse is bounded in entries, bytes and time. A file whose details can't
be read is still kept: each piece that couldn't be read, or isn't there, adds a warning, and
a model that can't be read at all gives just the one warning.
"""

from rollcall.print_requests.model_details.reader import read_model_details
from rollcall.print_requests.model_details.shape import (
    NOT_SLICED,
    PARSER_VERSION,
    ModelDetails,
    ModelFilament,
    Part,
    Plate,
    Slicer,
    stored_model_filaments,
)

__all__ = [
    "NOT_SLICED",
    "PARSER_VERSION",
    "ModelDetails",
    "ModelFilament",
    "Part",
    "Plate",
    "Slicer",
    "read_model_details",
    "stored_model_filaments",
]
