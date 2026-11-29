"""Reading a 3MF's details: its slicer, plates, model filaments and parts, from the owner's
real files (fixtures/3mf) and from small zips built here."""

import json
import zipfile
from pathlib import Path
from typing import Any

import pytest

from rollcall.print_requests.model_details import read_model_details

FIXTURES = Path(__file__).parent / "fixtures" / "3mf"
NOT_SLICED = "Not sliced: no grams or time in this file."


def details(name: str) -> dict[str, Any]:
    found = read_model_details(FIXTURES / name)
    assert found is not None
    return found.as_json()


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


def read(tmp_path: Path, entries: dict[str, str | bytes]) -> dict[str, Any] | None:
    found = read_model_details(zipped(tmp_path, entries))
    return None if found is None else found.as_json()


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

    assert found is not None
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

    assert found is not None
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

    assert found is not None
    assert found["plates"] == [{"number": 1, "seconds": None, "grams": 2, "objects": []}]
    assert [f["number"] for f in found["model_filaments"]] == [2]


def test_skipped_objects_are_left_off_their_plate(tmp_path: Path) -> None:
    objects = '<object name="kept.stl" skipped="false"/><object name="left.stl" skipped="true"/>'
    found = read(
        tmp_path,
        {
            "3D/3dmodel.model": application("BambuStudio-02.09.01.70"),
            "Metadata/slice_info.config": slice_info(plate(1, (1, "1"), extra=objects)),
        },
    )

    assert found is not None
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

    assert found is not None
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

    assert found is not None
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
        "warnings": [],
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
def test_a_model_that_isnt_safe_well_formed_xml_gives_no_details(
    tmp_path: Path, model: str
) -> None:
    assert read(tmp_path, {"3D/3dmodel.model": model}) is None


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

    assert found is not None
    assert found["sliced"] is False
    assert found["slicer"] == {"name": "BambuStudio", "version": "02.09.01.70"}


def test_a_file_that_isnt_a_zip_gives_no_details(tmp_path: Path) -> None:
    path = tmp_path / "model.3mf"
    path.write_bytes(b"not a zip")

    assert read_model_details(path) is None
