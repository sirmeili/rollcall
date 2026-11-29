"""Reading a 3MF model file's details: its slicer, plates, model filaments and parts (#79).

Only the zip's directory and a few small entries are read, through defusedxml; meshes are
streamed past. A file whose details can't be read is still kept: its details are None.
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
]
