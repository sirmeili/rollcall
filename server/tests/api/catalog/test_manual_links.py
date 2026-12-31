"""Manual catalog links: kept by every sync, moved along OFDB's merges, and kept when their
color leaves the catalog."""

from typing import Any

import pytest
from api_helpers import make_user, shown_product, shown_products
from fastapi import FastAPI
from fastapi.testclient import TestClient
from ofdb_fake import FakeSource, changed_export, export, gz, ok, refresh, variant
from stock_helpers import Roll, add_product, change_product, link, scan

from rollcall.domain.enums import Role

BLACK = Roll(variant_id="A00-K0")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> int:
    """The user who links products by hand."""
    return make_user(app, "frank", Role.EDITOR)


@pytest.fixture
def product_id(client: TestClient, token: str) -> int:
    """A scanned PLA Basic Black, linked from its tag by the sync."""
    scan(client, token, BLACK, "received")
    refresh(client)
    return shown_products(client)[0]["id"]


def _read(client: TestClient, product_id: int) -> dict[str, Any]:
    return shown_product(client, product_id)["product"]["catalog_link"]


def test_a_sync_never_replaces_a_manual_link(
    client: TestClient, frank: int, product_id: int
) -> None:
    link(client, product_id, "var-jade", user_id=frank)

    refresh(client)

    read = _read(client, product_id)
    assert read["uuid"] == "var-jade"
    assert read["linked_by"] == "frank"


def test_a_manual_link_follows_an_ofdb_merge(
    client: TestClient, frank: int, product_id: int, ofdb: FakeSource
) -> None:
    link(client, product_id, "var-jade", user_id=frank)
    linked = _read(client, product_id)
    merged = changed_export()
    merged["variants"].append(
        variant("var-white", "White", "#FFFFFF", "id-fil-pla-basic", moved_from=["var-jade"])
    )
    ofdb.serve(ok(gz(merged), etag='"v2"'))

    refresh(client)

    read = _read(client, product_id)
    assert read["uuid"] == "var-white"
    assert read["name"] == "White"
    assert read["how"] == "hand"
    assert (read["linked_by"], read["linked_at"]) == (linked["linked_by"], linked["linked_at"])


def test_a_manual_link_to_a_dropped_color_is_kept(
    client: TestClient, frank: int, product_id: int, ofdb: FakeSource
) -> None:
    link(client, product_id, "var-jade", user_id=frank)
    ofdb.serve(ok(gz(changed_export()), etag='"v2"'))  # Jade White is gone

    refresh(client)

    read = _read(client, product_id)
    assert read["in_catalog"] is False
    assert (read["uuid"], read["name"], read["line"], read["hexes"]) == (None,) * 4
    assert (read["was_line"], read["was_name"]) == ("PLA Basic", "Jade White")
    assert read["how"] == "hand"
    # It does not fall back to the tag's color: the person chose it.
    assert read["tag_link_exists"] is True


def _made_by_hand(client: TestClient) -> int:
    """A product added by hand with its default name, not linked."""
    refresh(client)
    return add_product(client, "PLA #FFFFFF", "FFFFFFFF")


def _name(client: TestClient, product_id: int) -> str:
    return shown_product(client, product_id)["product"]["display_name"]


@pytest.mark.parametrize(
    ("typed", "after"), [(None, "Jade White PLA Basic"), ("My white", "My white")]
)
def test_a_color_that_leaves_the_catalog_and_comes_back_renames_only_a_default_name(
    client: TestClient, ofdb: FakeSource, typed: str | None, after: str
) -> None:
    made = _made_by_hand(client)
    link(client, made, "var-jade")
    ofdb.serve(ok(gz(changed_export()), etag='"v2"'))  # Jade White is gone
    refresh(client)
    if typed is not None:
        change_product(client, made, display_name=typed)
    ofdb.serve(ok(gz(export()), etag='"v3"'))  # and back

    refresh(client)

    assert _name(client, made) == after


def test_a_change_of_an_existing_link_renames_nothing(client: TestClient, ofdb: FakeSource) -> None:
    made = _made_by_hand(client)
    link(client, made, "var-jade")
    merged = changed_export()
    merged["variants"].append(
        variant("var-white", "White", "#FFFFFF", "id-fil-pla-basic", moved_from=["var-jade"])
    )
    ofdb.serve(ok(gz(merged), etag='"v2"'))

    refresh(client)

    assert _read(client, made)["uuid"] == "var-white"
    assert _name(client, made) == "PLA #FFFFFF"
