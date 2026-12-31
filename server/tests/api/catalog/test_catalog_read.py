"""The catalog read: filament lines with their catalog colors."""

from datetime import datetime

import catalog_rows
from api_helpers import shown_catalog
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session
from stock_helpers import saved

from rollcall.db.catalog_models import CatalogSync, CatalogVariant


def test_before_the_first_sync_the_catalog_is_empty(client: TestClient) -> None:
    body = shown_catalog(client)

    assert body["synced"] is False
    assert body["lines"] == []
    assert body["dataset_version"] is None
    assert body["last_success_at"] is None


def test_lists_filament_lines_with_their_catalog_colors_in_catalog_order(
    client: TestClient, db: Session, catalog: None
) -> None:
    synced = db.scalars(select(CatalogSync)).one()

    body = shown_catalog(client)

    assert body["synced"] is True
    assert body["dataset_version"] == "2026.11.14"
    assert datetime.fromisoformat(body["last_success_at"]) == synced.finished_at
    assert [(line["name"], line["material"]) for line in body["lines"]] == [
        ("PLA Basic", "PLA"),
        ("PETG HF", "PETG"),
    ]
    pla, petg = body["lines"]
    assert pla["uuid"] == "fil-pla-basic"
    assert [c["name"] for c in pla["colors"]] == ["Black", "Jade White", "Arctic Whisper"]
    black, jade, gradient = pla["colors"]
    assert black["uuid"] == "var-black"
    assert black["hexes"] == ["000000"]
    assert black["discontinued"] is False
    assert black["multi_color"] is False
    assert jade["hexes"] == ["FFFFFF"]
    assert gradient["hexes"] == ["9CDBD9", "FFFFFF"]
    assert gradient["multi_color"] is True
    (cream,) = petg["colors"]
    assert cream["discontinued"] is True


def test_says_which_multi_color_catalog_colors_are_gradients(
    client: TestClient, catalog: None
) -> None:
    with saved(client) as session:
        session.get_one(CatalogVariant, "var-gradient").gradient = True
        dual = catalog_rows.color("var-dual", 9, "Aurora Purple", "7F3696", extra_hexes=["006EC9"])
        session.add(dual)

    (pla, _) = shown_catalog(client)["lines"]

    gradient = {c["name"]: c["gradient"] for c in pla["colors"]}
    assert gradient == {
        "Black": False,
        "Jade White": False,
        "Arctic Whisper": True,
        "Aurora Purple": False,
    }
