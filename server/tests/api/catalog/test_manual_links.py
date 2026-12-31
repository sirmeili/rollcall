"""Manual catalog links are kept when their color leaves the catalog."""

from typing import Any

import catalog_rows
import pytest
from api_helpers import make_user, shown_product, shown_products
from fastapi import FastAPI
from fastapi.testclient import TestClient
from stock_helpers import Roll, link, saved, scan

from rollcall.domain.enums import Role

BLACK = Roll(variant_id="A00-K0")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> int:
    """The user who links products by hand."""
    return make_user(app, "frank", Role.EDITOR)


@pytest.fixture
def product_id(client: TestClient, token: str, catalog: None) -> int:
    """A scanned PLA Basic Black, linked from its tag."""
    scan(client, token, BLACK, "received")
    return shown_products(client)[0]["id"]


def _read(client: TestClient, product_id: int) -> dict[str, Any]:
    return shown_product(client, product_id)["product"]["catalog_link"]


def test_a_manual_link_to_a_dropped_color_is_kept(
    client: TestClient, frank: int, product_id: int
) -> None:
    link(client, product_id, "var-jade", user_id=frank)

    with saved(client) as session:
        catalog_rows.drop_jade_white(session)

    read = _read(client, product_id)
    assert read["in_catalog"] is False
    assert (read["uuid"], read["name"], read["line"], read["hexes"]) == (None,) * 4
    assert (read["was_line"], read["was_name"]) == ("PLA Basic", "Jade White")
    assert read["how"] == "hand"
    # It does not fall back to the tag's color: the person chose it.
    assert read["tag_link_exists"] is True
