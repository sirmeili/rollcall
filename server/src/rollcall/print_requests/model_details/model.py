"""`3D/3dmodel.model`: the gate, which must read for anything else to be used. It gives the
slicer's `Application` and OrcaSlicer's own version, and the names of the objects on the
build, which a file with no slicer configs shows. Meshes are streamed past, never kept."""

from dataclasses import dataclass

from rollcall.print_requests.model_details import xml
from rollcall.print_requests.model_details.entries import MODEL, MODEL_BYTES, Archive

APPLICATION = "Application"
ORCA = "OrcaSlicer"


@dataclass(frozen=True)
class Model:
    # Its top-level metadata, by name: Application, OrcaSlicer and others.
    metadata: dict[str, str]
    # The named objects on the build, in build order.
    objects: list[str]


def read_model(archive: Archive) -> Model:
    """Unreadable when it can't be read."""
    metadata: dict[str, str] = {}
    names: dict[str, str] = {}
    built: list[str] = []
    depth = 0
    with archive.stream(MODEL, MODEL_BYTES) as source:
        for event, element in xml.stream(MODEL, source):
            if event == "start":
                depth += 1
                tag = xml.local(element)
                if tag == "object" and element.get("name"):
                    names[element.get("id", "")] = element.get("name", "")
                elif tag == "item":
                    built.append(element.get("objectid", ""))
                continue
            depth -= 1
            if depth == 1 and xml.local(element) == "metadata":
                name = element.get("name")
                if name:
                    metadata[name] = (element.text or "").strip()
    return Model(metadata=metadata, objects=[names[i] for i in built if i in names])
