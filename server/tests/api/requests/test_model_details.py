"""A 3MF's details, read when it is uploaded: in the upload's response, kept on the request
saved with it, and in the request's response."""

import asyncio
import io
import threading
import zipfile
from dataclasses import replace
from pathlib import Path
from typing import Any

import pytest
from api_helpers import CSRF, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, edit, person, submitted

from rollcall.domain.enums import Role
from rollcall.print_requests.files import ModelFiles
from rollcall.print_requests.model_details import ModelDetails, read_model_details

UPLOADS = f"{REQUESTS}/uploads"
FIXTURES = Path(__file__).parents[2] / "print_requests" / "fixtures" / "3mf"
ASCII_STL = b"solid cube\n  facet normal 0 0 1\n  endfacet\nendsolid cube\n"
# A 3MF whose model can't be read: no details, and the one warning.
UNREADABLE = {
    "parser_version": 1,
    "slicer": None,
    "sliced": False,
    "plates": [],
    "model_filaments": [],
    "parts": [],
    "warnings": ["RollCall couldn't read this model's details."],
}


def fixture(name: str) -> bytes:
    return (FIXTURES / name).read_bytes()


def three_mf(model: str) -> bytes:
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        archive.writestr("3D/3dmodel.model", model)
    return buffer.getvalue()


def uploaded(user: TestClient, content: bytes, name: str = "model.3mf") -> dict[str, Any]:
    response = user.post(
        UPLOADS,
        params={"name": name},
        content=content,
        headers={**CSRF, "Content-Type": "application/octet-stream"},
    )
    assert response.status_code == 201, response.text
    return response.json()


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


def test_an_upload_gives_its_details(sam: TestClient) -> None:
    found = uploaded(sam, fixture("sliced-all-plates.gcode.3mf"))["details"]

    assert found["slicer"] == {"name": "BambuStudio", "version": "02.09.01.70"}
    assert [(p["number"], p["seconds"], p["grams"]) for p in found["plates"]] == [
        (1, 774, 4),
        (2, 564, 1),
    ]
    assert [(f["number"], f["color"], f["grams"]) for f in found["model_filaments"]] == [
        (1, "8E9089", 3),
        (2, "000000", 1),
        (3, "C12E1F", 1),
    ]
    assert found["warnings"] == []


def test_a_project_file_upload_says_it_isnt_sliced(sam: TestClient) -> None:
    found = uploaded(sam, fixture("project.3mf"))["details"]

    assert found["sliced"] is False
    assert found["warnings"] == ["Not sliced: no grams or time in this file."]
    assert [p["name"] for p in found["parts"]] == ["tile.stl", "badge.stl", "peg.stl"]


def test_an_stl_has_no_details(sam: TestClient) -> None:
    assert uploaded(sam, ASCII_STL, "cube.stl")["details"] is None


def test_a_3mf_whose_details_cant_be_read_is_still_kept(sam: TestClient) -> None:
    file = uploaded(sam, three_mf("<model><unclosed></model>"))

    created = submitted(sam, upload_id=file["id"])

    assert file["details"] == UNREADABLE
    assert created["file"]["kind"] == "3mf"
    assert created["model_details"] == UNREADABLE
    assert sam.get(f"{REQUESTS}/{created['id']}").json()["model_details"] == UNREADABLE


def test_a_3mf_the_parser_fails_on_is_still_kept_as_unreadable(
    app: FastAPI, sam: TestClient, files_dir: Path
) -> None:
    def failing(path: Path) -> ModelDetails:
        raise RuntimeError("a parser bug")

    parts = app.state.print_requests
    app.state.print_requests = replace(
        parts, model_files=ModelFiles(files_dir, read_details=failing)
    )

    file = uploaded(sam, fixture("project.3mf"))

    assert file["details"] == UNREADABLE
    assert submitted(sam, upload_id=file["id"])["model_details"] == UNREADABLE


def test_saving_the_request_keeps_the_uploads_details(sam: TestClient) -> None:
    file = uploaded(sam, fixture("orca-sliced.gcode.3mf"))

    created = submitted(sam, upload_id=file["id"])

    assert created["model_details"] == file["details"]
    read = sam.get(f"{REQUESTS}/{created['id']}").json()
    assert read["model_details"]["slicer"] == {"name": "OrcaSlicer", "version": "2.5.2"}


def test_a_request_with_no_file_has_no_details(sam: TestClient) -> None:
    assert submitted(sam)["model_details"] is None


def test_replacing_the_file_replaces_its_details(sam: TestClient) -> None:
    created = submitted(sam, upload_id=uploaded(sam, fixture("project.3mf"))["id"])

    replaced = edit(sam, created["id"], upload_id=uploaded(sam, ASCII_STL, "cube.stl")["id"])

    assert replaced.json()["model_details"] is None


def test_removing_the_file_removes_its_details(sam: TestClient) -> None:
    created = submitted(sam, upload_id=uploaded(sam, fixture("project.3mf"))["id"])

    response = edit(sam, created["id"], remove_file=True)

    assert response.status_code == 200, response.text
    assert response.json()["model_details"] is None


def test_editors_and_admins_see_the_details(app: FastAPI, sam: TestClient) -> None:
    created = submitted(sam, upload_id=uploaded(sam, fixture("project.3mf"))["id"])
    path = f"{REQUESTS}/{created['id']}"

    for role in (Role.EDITOR, Role.ADMIN):
        assert signed_in(app, role).get(path).json()["model_details"] is not None


def test_the_file_is_read_off_the_event_loop(
    app: FastAPI, sam: TestClient, files_dir: Path
) -> None:
    threads: dict[str, int] = {}

    def recording(path: Path) -> ModelDetails | None:
        try:
            asyncio.get_running_loop()
            threads["loop"] = threading.get_ident()
        except RuntimeError:
            threads["read"] = threading.get_ident()
        return read_model_details(path)

    parts = app.state.print_requests
    app.state.print_requests = replace(
        parts, model_files=ModelFiles(files_dir, read_details=recording)
    )

    found = uploaded(sam, fixture("project.3mf"))

    assert "read" in threads and "loop" not in threads
    assert found["details"]["sliced"] is False
