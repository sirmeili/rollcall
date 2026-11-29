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
    BLACK,
    JADE_WHITE,
    edit,
    fixture,
    person,
    stock,
    submit,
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


def test_each_choice_says_the_model_filament_it_is_assigned_to(sam: TestClient) -> None:
    file = uploaded(sam, fixture("sliced-all-plates.gcode.3mf"))

    created = submitted(sam, upload_id=file["id"], choices=[choice(1), choice(2, BLACK), choice(3)])

    assert [c["model_filament"] for c in created["choices"]] == [1, 2, 3]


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


def test_a_model_filament_with_no_choice_is_refused(sam: TestClient) -> None:
    file = uploaded(sam, fixture(PROJECT))

    response = submit(sam, upload_id=file["id"], choices=[choice(1), choice(3)])

    assert problems(response) == {"choices": UNASSIGNED}


NOT_IN_FILE = "A choice is for a filament the model file doesn't have."


def test_an_assignment_to_a_model_filament_the_file_lacks_is_refused(sam: TestClient) -> None:
    # Filaments 4 and 5 are in the project, but no part uses them.
    file = uploaded(sam, fixture(PROJECT))

    response = submit(
        sam, upload_id=file["id"], choices=[choice(1), choice(2), choice(3), choice(4)]
    )

    assert problems(response) == {"choices": NOT_IN_FILE}


def test_two_choices_assigned_to_one_model_filament_are_refused(sam: TestClient) -> None:
    file = uploaded(sam, fixture(PROJECT))

    response = submit(
        sam, upload_id=file["id"], choices=[choice(1), choice(1, BLACK), choice(2), choice(3)]
    )

    assert problems(response) == {
        "choices": "Choose only one filament for each of the model's filaments."
    }


@pytest.mark.parametrize(
    ("content", "name"),
    [
        (ASCII_STL, "cube.stl"),
        (PLAIN_3MF, "model.3mf"),
    ],
    ids=["an STL", "a file with no model filaments"],
)
def test_a_file_with_no_model_filaments_takes_no_assignment(
    sam: TestClient, content: bytes, name: str
) -> None:
    file = uploaded(sam, content, name)

    response = submit(sam, upload_id=file["id"], choices=[choice(1)])

    assert problems(response) == {"choices": NOT_IN_FILE}


def test_a_request_with_no_file_takes_no_assignment(sam: TestClient) -> None:
    assert problems(submit(sam, choices=[choice(1)])) == {"choices": NOT_IN_FILE}


def test_unassigned_choices_are_saved_beside_the_assigned_ones(sam: TestClient) -> None:
    file = uploaded(sam, fixture(PROJECT))

    created = submitted(
        sam,
        upload_id=file["id"],
        choices=[choice(None, BLACK), choice(3), choice(1), choice(2), choice(None)],
    )

    assert [c["model_filament"] for c in created["choices"]] == [None, 3, 1, 2, None]


def test_one_product_can_be_chosen_for_two_model_filaments(
    sam: TestClient, client: TestClient, token: str
) -> None:
    product = stock(client, token, "0A2CA5FF", "PLA", "received")
    file = uploaded(sam, fixture(PROJECT))
    same = [{"product_id": product, "model_filament": n} for n in (1, 2)]

    created = submitted(sam, upload_id=file["id"], choices=[*same, choice(3)])

    assert [(c["product_id"], c["model_filament"]) for c in created["choices"]] == [
        (product, 1),
        (product, 2),
        (None, 3),
    ]


def test_choices_without_an_assignment_are_saved_as_before_with_no_model_filaments(
    sam: TestClient,
) -> None:
    created = submitted(sam, choices=[choice(None)])

    assert [c["model_filament"] for c in created["choices"]] == [None]


# --- Editing -----------------------------------------------------------------------------


ASSIGNED = [choice(1), choice(2), choice(3)]


def with_project(sam: TestClient) -> dict[str, Any]:
    file = uploaded(sam, fixture(PROJECT))
    return submitted(sam, upload_id=file["id"], choices=ASSIGNED)


def test_an_edit_keeping_the_file_is_held_to_its_model_filaments(sam: TestClient) -> None:
    created = with_project(sam)

    response = edit(sam, created["id"], choices=[choice(1), choice(2)])

    assert problems(response) == {"choices": UNASSIGNED}


def test_an_edit_can_move_an_assignment_to_another_choice(sam: TestClient) -> None:
    created = with_project(sam)

    response = edit(sam, created["id"], choices=[choice(3), choice(2, BLACK), choice(1)])

    assert response.status_code == 200, response.text
    assert [(c["catalog_color"], c["model_filament"]) for c in response.json()["choices"]] == [
        (JADE_WHITE, 3),
        (BLACK, 2),
        (JADE_WHITE, 1),
    ]


def test_changing_only_an_assignment_is_an_edit_to_the_filament(sam: TestClient) -> None:
    file = uploaded(sam, fixture(PROJECT))
    created = submitted(
        sam, upload_id=file["id"], choices=[choice(1), choice(2), choice(3), choice(None)]
    )

    response = edit(sam, created["id"], choices=[choice(None), choice(2), choice(3), choice(1)])

    assert response.status_code == 200, response.text
    assert response.json()["history"][0]["fields"] == ["filament"]


def test_removing_the_file_takes_the_choices_once_their_assignments_are_cleared(
    sam: TestClient,
) -> None:
    created = with_project(sam)

    kept_assignments = edit(sam, created["id"], remove_file=True, choices=ASSIGNED)
    cleared = edit(
        sam,
        created["id"],
        remove_file=True,
        choices=[choice(None), choice(None), choice(None)],
    )

    assert problems(kept_assignments) == {"choices": NOT_IN_FILE}
    assert cleared.status_code == 200, cleared.text
    assert [c["model_filament"] for c in cleared.json()["choices"]] == [None, None, None]


def test_a_replacing_files_own_model_filaments_are_the_ones_assigned_to(sam: TestClient) -> None:
    created = with_project(sam)
    # Plate 1 alone uses model filaments 1 and 2.
    single = uploaded(sam, fixture("sliced-single-plate.gcode.3mf"))

    old_assignments = edit(sam, created["id"], upload_id=single["id"], choices=ASSIGNED)
    reassigned = edit(
        sam, created["id"], upload_id=single["id"], choices=[choice(1), choice(2), choice(None)]
    )

    assert problems(old_assignments) == {"choices": NOT_IN_FILE}
    assert reassigned.status_code == 200, reassigned.text
    assert [c["model_filament"] for c in reassigned.json()["choices"]] == [1, 2, None]
