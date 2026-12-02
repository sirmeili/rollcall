"""Spool prices and default prices (#377): set in place by Editors and Admins, in minor units."""

from typing import Any

import pytest
from api_helpers import CSRF, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient

from rollcall.domain.enums import Role

# Each bad price, and the validation error it must get.
_BAD_PRICES: dict[Any, str] = {
    -1: "greater_than_equal",
    10_000_001: "less_than_equal",
    12.5: "int_type",
    "12": "int_type",
}


@pytest.fixture
def editor(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.EDITOR, username="editor")


@pytest.fixture
def admin_user(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.ADMIN, username="admin")


@pytest.fixture
def viewer(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.VIEWER, username="viewer")


def _product(editor: TestClient) -> int:
    body = {"display_name": "PLA Black", "filament_type": "PLA", "color_rgba": "000000FF"}
    response = editor.post("/api/v1/products", json=body, headers=CSRF)
    assert response.status_code == 201, response.text
    return response.json()["id"]


def _spool(editor: TestClient, product_id: int) -> int:
    response = editor.post("/api/v1/spools", json={"product_id": product_id}, headers=CSRF)
    assert response.status_code == 201, response.text
    return response.json()["id"]


def _patch_product(user: TestClient, product_id: int, body: dict[str, Any]) -> Any:
    return user.patch(f"/api/v1/products/{product_id}", json=body, headers=CSRF)


def _patch_spool(user: TestClient, spool_id: int, body: dict[str, Any]) -> Any:
    return user.patch(f"/api/v1/spools/{spool_id}", json=body, headers=CSRF)


def _price(spool: dict[str, Any]) -> tuple[Any, Any, Any]:
    return (spool["spool_price_minor"], spool["price_minor"], spool["price_source"])


def test_a_new_product_and_spool_have_no_price(editor: TestClient) -> None:
    product_id = _product(editor)

    spool = editor.get(f"/api/v1/spools/{_spool(editor, product_id)}").json()

    assert spool["product"]["default_price_minor"] is None
    assert _price(spool) == (None, None, None)


@pytest.mark.parametrize("role", ["editor", "admin_user"])
def test_editors_and_admins_set_and_clear_a_default_price(
    role: str, request: pytest.FixtureRequest, editor: TestClient
) -> None:
    user: TestClient = request.getfixturevalue(role)
    product_id = _product(editor)

    set_price = _patch_product(user, product_id, {"default_price_minor": 2499})
    cleared = _patch_product(user, product_id, {"default_price_minor": None})

    assert set_price.status_code == 200, set_price.text
    assert set_price.json()["default_price_minor"] == 2499
    assert cleared.status_code == 200, cleared.text
    assert cleared.json()["default_price_minor"] is None


def test_a_viewer_cant_set_a_default_price(editor: TestClient, viewer: TestClient) -> None:
    product_id = _product(editor)

    response = _patch_product(viewer, product_id, {"default_price_minor": 2499})

    assert response.status_code == 403
    inventory = viewer.get("/api/v1/inventory").json()
    assert inventory[0]["product"]["default_price_minor"] is None


def test_the_inventory_carries_the_default_price(editor: TestClient, viewer: TestClient) -> None:
    _patch_product(editor, _product(editor), {"default_price_minor": 1999})

    inventory = viewer.get("/api/v1/inventory").json()

    assert inventory[0]["product"]["default_price_minor"] == 1999


@pytest.mark.parametrize("price", list(_BAD_PRICES), ids=str)
def test_a_default_price_out_of_range_is_refused(editor: TestClient, price: Any) -> None:
    product_id = _product(editor)

    response = _patch_product(editor, product_id, {"default_price_minor": price})

    assert response.status_code == 422
    [error] = response.json()["detail"]
    assert error["loc"][-1] == "default_price_minor"
    assert error["type"] == _BAD_PRICES[price]


def test_a_spool_without_its_own_price_takes_its_products_default(
    editor: TestClient, viewer: TestClient
) -> None:
    product_id = _product(editor)
    spool_id = _spool(editor, product_id)
    _patch_product(editor, product_id, {"default_price_minor": 1999})

    spool = viewer.get(f"/api/v1/spools/{spool_id}").json()

    assert _price(spool) == (None, 1999, "default")


@pytest.mark.parametrize("role", ["editor", "admin_user"])
def test_editors_and_admins_set_a_spool_price_over_the_default(
    role: str, request: pytest.FixtureRequest, editor: TestClient, viewer: TestClient
) -> None:
    user: TestClient = request.getfixturevalue(role)
    product_id = _product(editor)
    spool_id = _spool(editor, product_id)
    _patch_product(editor, product_id, {"default_price_minor": 1999})

    response = _patch_spool(user, spool_id, {"spool_price_minor": 1450})

    assert response.status_code == 200, response.text
    assert _price(response.json()) == (1450, 1450, "spool")
    listed = viewer.get("/api/v1/spools").json()["items"][0]
    assert _price(listed) == (1450, 1450, "spool")


def test_a_spool_price_of_zero_is_its_own_price(editor: TestClient) -> None:
    product_id = _product(editor)
    spool_id = _spool(editor, product_id)
    _patch_product(editor, product_id, {"default_price_minor": 1999})

    response = _patch_spool(editor, spool_id, {"spool_price_minor": 0})

    assert _price(response.json()) == (0, 0, "spool")


def test_clearing_a_spool_price_falls_back_to_the_default(editor: TestClient) -> None:
    product_id = _product(editor)
    spool_id = _spool(editor, product_id)
    _patch_product(editor, product_id, {"default_price_minor": 1999})
    _patch_spool(editor, spool_id, {"spool_price_minor": 1450})

    response = _patch_spool(editor, spool_id, {"spool_price_minor": None})

    assert response.status_code == 200, response.text
    assert _price(response.json()) == (None, 1999, "default")


def test_clearing_a_spool_price_with_no_default_leaves_no_price(editor: TestClient) -> None:
    spool_id = _spool(editor, _product(editor))
    _patch_spool(editor, spool_id, {"spool_price_minor": 1450})

    response = _patch_spool(editor, spool_id, {"spool_price_minor": None})

    assert _price(response.json()) == (None, None, None)


def test_a_spool_price_leaves_location_and_notes_alone(editor: TestClient) -> None:
    spool_id = _spool(editor, _product(editor))
    _patch_spool(editor, spool_id, {"location": "Shelf A", "notes": "bulk buy"})

    spool = _patch_spool(editor, spool_id, {"spool_price_minor": 1450}).json()

    assert (spool["location"], spool["notes"]) == ("Shelf A", "bulk buy")


def test_a_viewer_cant_set_a_spool_price(editor: TestClient, viewer: TestClient) -> None:
    spool_id = _spool(editor, _product(editor))

    response = _patch_spool(viewer, spool_id, {"spool_price_minor": 1450})

    assert response.status_code == 403
    assert _price(viewer.get(f"/api/v1/spools/{spool_id}").json()) == (None, None, None)


@pytest.mark.parametrize("price", list(_BAD_PRICES), ids=str)
def test_a_spool_price_out_of_range_is_refused(editor: TestClient, price: Any) -> None:
    spool_id = _spool(editor, _product(editor))

    response = _patch_spool(editor, spool_id, {"spool_price_minor": price})

    assert response.status_code == 422
    [error] = response.json()["detail"]
    assert error["loc"][-1] == "spool_price_minor"
    assert error["type"] == _BAD_PRICES[price]
