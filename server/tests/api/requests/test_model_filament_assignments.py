"""Assigning filament choices to the model file's model filaments, on submit and on every
edit: each model filament has exactly one choice assigned to it, and a choice is assigned to
at most one."""

import io
import zipfile
from typing import Any

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import (
    JADE_WHITE,
    fixture,
    person,
    stock,
    submitted,
    uploaded,
)

# project.3mf and sliced-all-plates.gcode.3mf both have model filaments 1, 2 and 3.
PROJECT = "project.3mf"
ASCII_STL = b"solid cube\n  facet normal 0 0 1\n  endfacet\nendsolid cube\n"


def _plain_3mf() -> bytes:
    """A 3MF from software other than Bambu Studio: objects, and no model filaments."""
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w") as archive:
        archive.writestr(
            "3D/3dmodel.model",
            '<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">'
            '<resources><object id="1" name="cube"/></resources>'
            '<build><item objectid="1"/></build></model>',
        )
    return buffer.getvalue()


PLAIN_3MF = _plain_3mf()


def choice(model_filament: int | None, color: str = JADE_WHITE) -> dict[str, Any]:
    return {"catalog_color": color, "note": "", "model_filament": model_filament}


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


def test_each_model_filament_suggests_the_in_stock_products_closest_to_its_color(
    sam: TestClient, client: TestClient, token: str
) -> None:
    black = stock(client, token, "000000FF", "PLA", "received")
    near_black = stock(client, token, "0A0A0AFF", "PETG", "received")
    stock(client, token, "FFFFFFFF", "PLA", "received")
    # Model filament 2 is black PLA; 1 is grey and 3 red, far from any of these.
    file = uploaded(sam, fixture("sliced-all-plates.gcode.3mf"))

    similar = {f["number"]: f["similar"] for f in file["details"]["model_filaments"]}

    assert [(s["product_id"], s["different_material"]) for s in similar[2]] == [
        (black, False),
        (near_black, True),
    ]
    assert similar[1] == similar[3] == []


def test_a_request_suggests_products_for_its_model_filaments_too(
    sam: TestClient, client: TestClient, token: str
) -> None:
    black = stock(client, token, "000000FF", "PLA", "received")
    created = submitted(
        sam,
        upload_id=uploaded(sam, fixture(PROJECT))["id"],
        choices=[choice(1), choice(2), choice(3)],
    )

    read = sam.get(f"/api/v1/requests/{created['id']}").json()

    by_number = {f["number"]: f["similar"] for f in read["model_details"]["model_filaments"]}
    assert [s["product_id"] for s in by_number[2]] == [black]


UNASSIGNED = "Choose a filament for each of the model's filaments."


def problems(response: Any) -> dict[str, str]:
    assert response.status_code == 422, response.text
    return response.json()["detail"]["problems"]


NOT_IN_FILE = "A choice is for a filament the model file doesn't have."


# --- Editing -----------------------------------------------------------------------------


ASSIGNED = [choice(1), choice(2), choice(3)]


def with_project(sam: TestClient) -> dict[str, Any]:
    file = uploaded(sam, fixture(PROJECT))
    return submitted(sam, upload_id=file["id"], choices=ASSIGNED)
