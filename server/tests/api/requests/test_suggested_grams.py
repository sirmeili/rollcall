"""The grams the model file suggests for each filament choice, which Approve pre-fills: a
assigned model filament's grams times the quantity, for Admins only."""

from typing import Any

import pytest
from api_helpers import signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import (
    BLACK,
    JADE_WHITE,
    REQUESTS,
    fixture,
    person,
    submitted,
    uploaded,
)

from rollcall.domain.enums import Role

# In sliced-all-plates.gcode.3mf, model filament 1 uses 3 g, 2 uses 1 g and 3 uses 1 g.
SLICED = "sliced-all-plates.gcode.3mf"


def choice(model_filament: int | None, color: str = JADE_WHITE) -> dict[str, Any]:
    return {"catalog_color": color, "note": "", "model_filament": model_filament}


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def admin(app: FastAPI) -> TestClient:
    return signed_in(app, Role.ADMIN)


def requested(sam: TestClient, name: str, choices: list[dict[str, Any]]) -> str:
    """The path of a request for 3 of the model in fixture `name`."""
    file = uploaded(sam, fixture(name))
    created = submitted(sam, upload_id=file["id"], quantity=3, choices=choices)
    return f"{REQUESTS}/{created['id']}"


def suggested(user: TestClient, path: str) -> list[int | None]:
    return [c["suggested_grams"] for c in user.get(path).json()["choices"]]


def test_an_assigned_choice_suggests_its_model_filaments_grams_times_the_quantity(
    sam: TestClient, admin: TestClient
) -> None:
    path = requested(sam, SLICED, [choice(1), choice(2, BLACK), choice(3)])

    assert suggested(admin, path) == [9, 3, 3]


def test_an_unassigned_choice_suggests_nothing(sam: TestClient, admin: TestClient) -> None:
    path = requested(sam, SLICED, [choice(1), choice(None, BLACK), choice(2), choice(3)])

    assert suggested(admin, path) == [9, None, 3, 3]


def test_a_project_files_choices_suggest_nothing(sam: TestClient, admin: TestClient) -> None:
    # project.3mf isn't sliced: its model filaments have no grams.
    path = requested(sam, "project.3mf", [choice(1), choice(2, BLACK), choice(3)])

    assert suggested(admin, path) == [None, None, None]


def test_a_request_with_no_file_suggests_nothing(sam: TestClient, admin: TestClient) -> None:
    created = submitted(sam)

    assert suggested(admin, f"{REQUESTS}/{created['id']}") == [None]


def test_only_admins_are_given_suggested_grams(app: FastAPI, sam: TestClient) -> None:
    path = requested(sam, SLICED, [choice(1), choice(2, BLACK), choice(3)])

    for user in (sam, signed_in(app, Role.EDITOR)):
        assert all("suggested_grams" not in c for c in user.get(path).json()["choices"])
