"""Reading a 3MF's details: its slicer, plates, model filaments and parts, from the owner's
real files (fixtures/3mf) and from small zips built here."""

import json
import zipfile
from pathlib import Path
from typing import Any

import pytest

from rollcall.print_requests.files import ModelFiles
from rollcall.print_requests.model_details import ModelDetails, read_model_details

FIXTURES = Path(__file__).parent / "fixtures" / "3mf"
NOT_SLICED = "Not sliced: no grams or time in this file."
ESTIMATES = "Couldn't read the slicer's estimates: grams and time will be entered by hand."
PARTS = "Couldn't read the parts list."
FILAMENTS = "Couldn't read the filament list."
NO_SLICER = "This file has no slicer details: only its objects are shown."
# What a file whose model can't be read keeps: no details, and the one warning.
UNREADABLE = {
    "parser_version": 1,
    "slicer": None,
    "sliced": False,
    "plates": [],
    "model_filaments": [],
    "parts": [],
    "warnings": ["RollCall couldn't read this model's details."],
}


def details(name: str) -> dict[str, Any]:
    return read_model_details(FIXTURES / name).as_json()


def test_a_sliced_single_plate_file() -> None:
    found = details("sliced-single-plate.gcode.3mf")

    assert found["slicer"] == {"name": "BambuStudio", "version": "02.09.01.70"}
    assert found["sliced"] is True
    assert found["plates"] == [{"number": 1, "seconds": 774, "grams": 4, "objects": ["tile.stl"]}]
    assert found["model_filaments"] == [
        {"number": 1, "type": "PLA", "color": "8E9089", "grams": 3},
        {"number": 2, "type": "PLA", "color": "000000", "grams": 1},
    ]
    assert found["parts"] == []
    assert found["warnings"] == []


def test_a_sliced_all_plates_file_has_each_plate_and_its_objects() -> None:
    found = details("sliced-all-plates.gcode.3mf")

    assert found["sliced"] is True
    assert found["plates"] == [
        {"number": 1, "seconds": 774, "grams": 4, "objects": ["tile.stl"]},
        {"number": 2, "seconds": 564, "grams": 1, "objects": ["peg.stl"]},
    ]
    # Filaments 4 and 5 are in the project, but no plate uses them.
    assert found["model_filaments"] == [
        {"number": 1, "type": "PLA", "color": "8E9089", "grams": 3},
        {"number": 2, "type": "PLA", "color": "000000", "grams": 1},
        {"number": 3, "type": "PLA", "color": "C12E1F", "grams": 1},
    ]
    assert found["parts"] == []


def test_a_project_file_has_its_parts_and_no_estimates() -> None:
    found = details("project.3mf")

    assert found["slicer"] == {"name": "BambuStudio", "version": "02.09.01.70"}
    assert found["sliced"] is False
    assert found["plates"] == [
        {"number": 1, "seconds": None, "grams": None, "objects": ["tile.stl"]},
        {"number": 2, "seconds": None, "grams": None, "objects": ["peg.stl"]},
    ]
    # Only the filaments a part uses: 4 and 5 are in the project but on no part.
    assert found["model_filaments"] == [
        {"number": 1, "type": "PLA", "color": "8E9089", "grams": None},
        {"number": 2, "type": "PLA", "color": "000000", "grams": None},
        {"number": 3, "type": "PLA", "color": "C12E1F", "grams": None},
    ]
    # badge.stl names its own filament; tile.stl and peg.stl take their object's.
    assert found["parts"] == [
        {"name": "tile.stl", "plate": 1, "model_filament": 1},
        {"name": "badge.stl", "plate": 1, "model_filament": 2},
        {"name": "peg.stl", "plate": 2, "model_filament": 3},
    ]
    assert found["warnings"] == [NOT_SLICED]


def test_an_orcaslicer_file_names_orcaslicer_over_the_bambu_studio_it_came_from() -> None:
    found = details("orca-sliced.gcode.3mf")

    assert found["slicer"] == {"name": "OrcaSlicer", "version": "2.5.2"}
    assert found["plates"] == [{"number": 1, "seconds": 772, "grams": 4, "objects": ["tile.stl"]}]
    assert found["model_filaments"] == [
        {"number": 1, "type": "PLA", "color": "8E9089", "grams": 3},
        {"number": 2, "type": "PLA", "color": "000000", "grams": 1},
    ]


def test_details_say_which_parser_read_them() -> None:
    assert details("project.3mf")["parser_version"] == 1


# Small zips built here, for what the real files don't show.

MODEL = '<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">{}</model>'


def zipped(tmp_path: Path, entries: dict[str, str | bytes]) -> Path:
    path = tmp_path / "model.3mf"
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, content in entries.items():
            archive.writestr(name, content)
    return path


def read(tmp_path: Path, entries: dict[str, str | bytes]) -> dict[str, Any]:
    return read_model_details(zipped(tmp_path, entries)).as_json()


def application(name: str) -> str:
    return MODEL.format(f'<metadata name="Application">{name}</metadata>')


def slice_info(*plates: str, header: str = "") -> str:
    return f"<config><header>{header}</header>{''.join(plates)}</config>"


def plate(index: int, *filaments: tuple[int, str], extra: str = "") -> str:
    used = "".join(
        f'<filament id="{number}" type="PLA" color="#FFFFFF" used_g="{grams}"/>'
        for number, grams in filaments
    )
    return (
        f'<plate><metadata key="index" value="{index}"/>'
        f'<metadata key="prediction" value="60"/>{extra}{used}</plate>'
    )


def test_grams_are_rounded_up_on_each_plate_then_added(tmp_path: Path) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": application("BambuStudio-02.09.01.70"),
            "Metadata/slice_info.config": slice_info(
                plate(1, (1, "0.4"), (2, "2.0")), plate(2, (1, "0.4"))
            ),
        },
    )

    # 0.4 g on each of two plates is 1 g twice, not 0.8 g rounded up once.
    assert [(f["number"], f["grams"]) for f in found["model_filaments"]] == [(1, 2), (2, 2)]
    assert [p["grams"] for p in found["plates"]] == [3, 1]


def test_type_and_color_come_from_the_project_when_the_estimates_lack_them(
    tmp_path: Path,
) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": application("BambuStudio-02.09.01.70"),
            "Metadata/slice_info.config": slice_info(
                '<plate><metadata key="index" value="1"/><filament id="2" used_g="1.5"/></plate>'
            ),
            "Metadata/project_settings.config": json.dumps(
                {"filament_type": ["PLA", "PETG"], "filament_colour": ["#000000", "#ff8800ff"]}
            ),
        },
    )

    assert found["model_filaments"] == [
        {"number": 2, "type": "PETG", "color": "FF8800", "grams": 2}
    ]


def test_estimates_that_arent_numbers_are_left_out(tmp_path: Path) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": application("BambuStudio-02.09.01.70"),
            "Metadata/slice_info.config": slice_info(
                '<plate><metadata key="index" value="1"/><metadata key="prediction" value="soon"/>'
                '<filament id="1" used_g="lots"/><filament id="2" used_g="1.2"/></plate>'
            ),
        },
    )

    assert found["plates"] == [{"number": 1, "seconds": None, "grams": 2, "objects": []}]
    # Filament 1 is still used, so it is still a model filament: its grams are unknown.
    assert [(f["number"], f["grams"]) for f in found["model_filaments"]] == [(1, None), (2, 2)]


def test_a_filament_whose_grams_cant_be_read_on_one_plate_has_no_grams(tmp_path: Path) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": application("BambuStudio-02.09.01.70"),
            "Metadata/slice_info.config": slice_info(
                plate(1, (1, "1.5")), plate(2, (1, "lots"), (2, "1"))
            ),
        },
    )

    # 2 g is only part of what filament 1 uses: its total is unknown.
    assert [(f["number"], f["grams"]) for f in found["model_filaments"]] == [(1, None), (2, 1)]
    assert found["warnings"] == [ESTIMATES]


def test_skipped_objects_are_left_off_their_plate(tmp_path: Path) -> None:
    objects = '<object name="kept.stl" skipped="false"/><object name="left.stl" skipped="true"/>'
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": application("BambuStudio-02.09.01.70"),
            "Metadata/slice_info.config": slice_info(plate(1, (1, "1"), extra=objects)),
        },
    )

    assert found["plates"][0]["objects"] == ["kept.stl"]


def test_modifiers_are_not_parts(tmp_path: Path) -> None:
    settings = (
        '<config><object id="1"><metadata key="name" value="box"/>'
        '<metadata key="extruder" value="1"/>'
        '<part id="1" subtype="normal_part"><metadata key="name" value="box.stl"/></part>'
        '<part id="2" subtype="modifier_part"><metadata key="name" value="infill"/>'
        '<metadata key="extruder" value="2"/></part></object>'
        '<plate><metadata key="plater_id" value="1"/>'
        '<model_instance><metadata key="object_id" value="1"/></model_instance></plate></config>'
    )
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": application("BambuStudio-02.09.01.70"),
            "Metadata/model_settings.config": settings,
        },
    )

    assert found["parts"] == [{"name": "box.stl", "plate": 1, "model_filament": 1}]
    assert [f["number"] for f in found["model_filaments"]] == [1]


@pytest.mark.parametrize(
    ("model", "header", "slicer"),
    [
        (
            application("PrusaSlicer-2.8.1+win64"),
            "",
            {"name": "PrusaSlicer", "version": "2.8.1+win64"},
        ),
        (application("SomeSlicer"), "", {"name": "SomeSlicer", "version": None}),
        (
            MODEL.format(""),
            '<header_item key="X-BBL-Client-Version" value="02.09.01.70"/>',
            {"name": "BambuStudio", "version": "02.09.01.70"},
        ),
        (MODEL.format(""), "", None),
    ],
    ids=["another-fork", "no-version", "client-version-only", "none"],
)
def test_the_slicer_is_whatever_the_file_says(
    tmp_path: Path, model: str, header: str, slicer: dict[str, Any] | None
) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": model,
            "Metadata/slice_info.config": slice_info(plate(1, (1, "1")), header=header),
        },
    )

    assert found["slicer"] == slicer


def test_a_plain_3mf_gives_the_objects_on_its_build(tmp_path: Path) -> None:
    model = MODEL.format(
        '<metadata name="Application">PrusaSlicer-2.8.1</metadata>'
        '<resources><object id="1" name="Cube" type="model"><mesh><vertices>'
        '<vertex x="0" y="0" z="0"/></vertices></mesh></object>'
        '<object id="2" name="Unused" type="model"/></resources>'
        '<build><item objectid="1"/></build>'
    )

    found = read(tmp_path, {"3D/3dmodel.model": model})

    assert found == {
        "parser_version": 1,
        "slicer": {"name": "PrusaSlicer", "version": "2.8.1"},
        "sliced": False,
        "plates": [{"number": 1, "seconds": None, "grams": None, "objects": ["Cube"]}],
        "model_filaments": [],
        "parts": [],
        "warnings": [NO_SLICER],
    }


LAUGHS = (
    '<?xml version="1.0"?><!DOCTYPE m [<!ENTITY a "ha"><!ENTITY b "&a;&a;&a;&a;">]>'
    '<model><metadata name="Application">&b;</metadata></model>'
)
EXTERNAL = (
    '<?xml version="1.0"?><!DOCTYPE m [<!ENTITY x SYSTEM "file:///etc/passwd">]>'
    '<model><metadata name="Application">&x;</metadata></model>'
)


@pytest.mark.parametrize(
    "model", [LAUGHS, EXTERNAL, "<model><unclosed></model>"], ids=["laughs", "external", "bad"]
)
def test_a_model_that_isnt_safe_well_formed_xml_cant_be_read(tmp_path: Path, model: str) -> None:
    assert read(tmp_path, {"3D/3dmodel.model": model}) == UNREADABLE


@pytest.mark.parametrize("config", ["slice_info", "project_settings"])
def test_a_config_that_cant_be_read_is_left_out(tmp_path: Path, config: str) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": application("BambuStudio-02.09.01.70"),
            "Metadata/slice_info.config": LAUGHS if config == "slice_info" else slice_info(),
            "Metadata/project_settings.config": "{not json" if config != "slice_info" else "[]",
        },
    )

    assert found["sliced"] is False
    assert found["slicer"] == {"name": "BambuStudio", "version": "02.09.01.70"}


# Each piece that is missing or can't be read adds its warning, and the rest is shown.

PART_SETTINGS = (
    '<config><object id="1"><metadata key="name" value="box"/>'
    '<metadata key="extruder" value="{extruder}"/>'
    '<part id="1" subtype="normal_part"><metadata key="name" value="box.stl"/></part></object>'
    '<plate><metadata key="plater_id" value="1"/>'
    '<model_instance><metadata key="object_id" value="1"/></model_instance></plate></config>'
)
HOSTILE = [LAUGHS, EXTERNAL, "<config><unclosed></config>"]
HOSTILE_IDS = ["laughs", "external", "bad"]


@pytest.mark.parametrize("config", HOSTILE, ids=HOSTILE_IDS)
def test_estimates_that_cant_be_read_are_entered_by_hand(tmp_path: Path, config: str) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": BAMBU,
            "Metadata/slice_info.config": config,
            "Metadata/model_settings.config": PART_SETTINGS.format(extruder=1),
        },
    )

    assert found["sliced"] is False
    assert found["warnings"] == [ESTIMATES]
    assert found["parts"] == [{"name": "box.stl", "plate": 1, "model_filament": 1}]


@pytest.mark.parametrize(
    "estimates",
    [
        '<metadata key="prediction" value="soon"/><filament id="1" used_g="1"/>',
        '<metadata key="prediction" value="60"/>',
        '<metadata key="prediction" value="60"/><filament id="1" used_g="1"/>'
        '<filament id="2" used_g="lots"/>',
    ],
    ids=["no-time", "no-filaments", "a-filament-without-grams"],
)
def test_a_plate_whose_estimates_cant_be_read_says_so(tmp_path: Path, estimates: str) -> None:
    sliced = slice_info(f'<plate><metadata key="index" value="1"/>{estimates}</plate>')

    found = read(tmp_path, {"3D/3dmodel.model": BAMBU, "Metadata/slice_info.config": sliced})

    assert found["sliced"] is True
    assert found["warnings"][0] == ESTIMATES
    assert [p["number"] for p in found["plates"]] == [1]


def test_a_sliced_file_with_no_filaments_says_so(tmp_path: Path) -> None:
    sliced = slice_info('<plate><metadata key="prediction" value="60"/></plate>')

    found = read(tmp_path, {"3D/3dmodel.model": BAMBU, "Metadata/slice_info.config": sliced})

    assert found["warnings"] == [ESTIMATES, FILAMENTS]


def test_a_project_file_with_no_parts_list_says_so(tmp_path: Path) -> None:
    project = json.dumps({"filament_type": ["PLA"], "filament_colour": ["#000000"]})

    found = read(
        tmp_path,
        {"3D/3dmodel.model": BAMBU, "Metadata/project_settings.config": project},
    )

    assert found["warnings"] == [NOT_SLICED, PARTS, FILAMENTS]
    assert found["model_filaments"] == []


@pytest.mark.parametrize("config", HOSTILE, ids=HOSTILE_IDS)
def test_a_parts_list_that_cant_be_read_says_so(tmp_path: Path, config: str) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": BAMBU,
            "Metadata/slice_info.config": slice_info(),
            "Metadata/model_settings.config": config,
        },
    )

    assert found["slicer"] == {"name": "BambuStudio", "version": "02.09.01.70"}
    assert found["warnings"] == [NOT_SLICED, PARTS, FILAMENTS]


def test_a_project_file_whose_parts_use_no_filament_says_so(tmp_path: Path) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": BAMBU,
            "Metadata/model_settings.config": PART_SETTINGS.format(extruder="none"),
        },
    )

    assert found["plates"] == [{"number": 1, "seconds": None, "grams": None, "objects": ["box"]}]
    assert found["warnings"] == [NOT_SLICED, FILAMENTS]


@pytest.mark.parametrize("project", ["{not json", "[1, 2]", "[" * 100_000])
def test_a_project_settings_that_cant_be_read_leaves_out_types_and_colors(
    tmp_path: Path, project: str
) -> None:
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": BAMBU,
            "Metadata/model_settings.config": PART_SETTINGS.format(extruder=1),
            "Metadata/project_settings.config": project,
        },
    )

    assert found["model_filaments"] == [{"number": 1, "type": None, "color": None, "grams": None}]
    assert found["warnings"] == [NOT_SLICED]


def test_a_file_that_isnt_a_zip_cant_be_read(tmp_path: Path) -> None:
    path = tmp_path / "model.3mf"
    path.write_bytes(b"not a zip")

    assert read_model_details(path).as_json() == UNREADABLE


def test_a_zip_with_no_model_cant_be_read(tmp_path: Path) -> None:
    assert read(tmp_path, {"Metadata/slice_info.config": slice_info()}) == UNREADABLE


def test_a_zip_with_more_than_2000_entries_cant_be_read(tmp_path: Path) -> None:
    entries: dict[str, str | bytes] = {"3D/3dmodel.model": application("PrusaSlicer-2.8.1")}
    entries.update({f"thumbnails/{n}.png": "" for n in range(2_000)})

    assert read(tmp_path, entries) == UNREADABLE


def test_a_zip_with_2000_entries_is_read(tmp_path: Path) -> None:
    entries: dict[str, str | bytes] = {"3D/3dmodel.model": application("PrusaSlicer-2.8.1")}
    entries.update({f"thumbnails/{n}.png": "" for n in range(1_999)})

    assert read(tmp_path, entries)["slicer"] == {"name": "PrusaSlicer", "version": "2.8.1"}


# The bounds: a hostile file is read no further than they allow.

BAMBU = application("BambuStudio-02.09.01.70")
OVER_A_CONFIG = 20 * 1024 * 1024 + 1


def lying_about_size(path: Path, name: str, size: int) -> None:
    """Make the zip's headers say `name` decompresses to `size` bytes."""
    content = bytearray(path.read_bytes())
    with zipfile.ZipFile(path) as archive:
        local = archive.getinfo(name).header_offset
    # The local header's uncompressed size, then the central directory's.
    content[local + 22 : local + 26] = size.to_bytes(4, "little")
    central = content.index(b"PK\x01\x02")
    while content[central + 46 : central + 46 + len(name)] != name.encode():
        central = content.index(b"PK\x01\x02", central + 1)
    content[central + 24 : central + 28] = size.to_bytes(4, "little")
    path.write_bytes(bytes(content))


def test_a_slicer_config_over_20_mb_cant_be_read(tmp_path: Path) -> None:
    padded = slice_info(plate(1, (1, "1"))) + " " * OVER_A_CONFIG

    found = read(tmp_path, {"3D/3dmodel.model": BAMBU, "Metadata/slice_info.config": padded})

    assert found["sliced"] is False
    assert ESTIMATES in found["warnings"]


def test_a_slicer_config_whose_header_lies_about_its_size_cant_be_read(tmp_path: Path) -> None:
    padded = slice_info(plate(1, (1, "1"))) + " " * OVER_A_CONFIG
    path = zipped(tmp_path, {"3D/3dmodel.model": BAMBU, "Metadata/slice_info.config": padded})
    lying_about_size(path, "Metadata/slice_info.config", 100)

    found = read_model_details(path).as_json()

    assert found["sliced"] is False
    assert ESTIMATES in found["warnings"]


def test_a_slicer_config_in_a_compression_no_one_reads_cant_be_read(tmp_path: Path) -> None:
    path = zipped(tmp_path, {"3D/3dmodel.model": BAMBU, "Metadata/slice_info.config": slice_info()})
    content = bytearray(path.read_bytes())
    central = content.index(b"PK\x01\x02")
    while b"slice_info" not in content[central + 46 : central + 80]:
        central = content.index(b"PK\x01\x02", central + 1)
    # The central directory's compression method: 99, which zipfile can't decompress.
    content[central + 10 : central + 12] = (99).to_bytes(2, "little")
    path.write_bytes(bytes(content))

    assert read_model_details(path).as_json()["warnings"][0] == ESTIMATES


class Clock:
    """A clock that moves on `step` seconds each time it is read."""

    def __init__(self, step: float) -> None:
        self.now = 0.0
        self.step = step

    def __call__(self) -> float:
        self.now += self.step
        return self.now


def test_a_model_still_being_read_at_the_deadline_cant_be_read(tmp_path: Path) -> None:
    path = zipped(tmp_path, {"3D/3dmodel.model": application("PrusaSlicer-2.8.1")})

    assert read_model_details(path, clock=Clock(step=10)).as_json() == UNREADABLE


def test_what_is_still_being_read_at_the_deadline_cant_be_read(tmp_path: Path) -> None:
    # A second a read: the small model reads in two, then the deadline passes in the large
    # slice_info, and nothing after it is read.
    padded = slice_info(plate(1, (1, "1"))) + " " * (2 * 1024 * 1024)
    settings = '<config><plate><metadata key="plater_id" value="1"/></plate></config>'
    path = zipped(
        tmp_path,
        {
            "3D/3dmodel.model": BAMBU,
            "Metadata/slice_info.config": padded,
            "Metadata/model_settings.config": settings,
        },
    )

    found = read_model_details(path, clock=Clock(step=1)).as_json()

    assert found["slicer"] == {"name": "BambuStudio", "version": "02.09.01.70"}
    assert found["plates"] == []
    assert found["warnings"] == [ESTIMATES, PARTS, FILAMENTS]


def test_a_file_read_within_the_deadline_is_read(tmp_path: Path) -> None:
    path = zipped(tmp_path, {"3D/3dmodel.model": application("PrusaSlicer-2.8.1")})

    found = read_model_details(path, clock=Clock(step=0.001)).as_json()

    assert found["slicer"] == {"name": "PrusaSlicer", "version": "2.8.1"}


def test_a_reader_that_fails_reads_as_a_model_that_cant_be_read(tmp_path: Path) -> None:
    def failing(path: Path) -> ModelDetails:
        raise RuntimeError("a bug in the parser")

    files = ModelFiles(tmp_path, read_details=failing)

    assert files.read_details("stored").as_json() == UNREADABLE
