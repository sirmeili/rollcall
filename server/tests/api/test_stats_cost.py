"""Stats (#382): filament cost per period and use by product, grouped by product, filament
line or material.

A job's filament cost on a spool is its reconciled grams used times the spool's cost per
gram: its price (its own, else its product's default) over its net weight. Grams on a spool
with no price or no net weight are counted as grams with no price, never as free."""

from typing import Any

import pytest
from api_helpers import CSRF, scan, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from test_stats import at, empty, job, seen_by_ams, stats

from rollcall.db.catalog_models import (
    BambuColorCode,
    CatalogBrand,
    CatalogFilament,
    CatalogSize,
    CatalogVariant,
)
from rollcall.db.models import Product, Spool
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role

PETG_HF = {
    "material_id": "GFG02",
    "variant_id": "G02-W00",
    "filament_type": "PETG",
    "detailed_filament_type": "PETG HF",
    "color_rgba": "FFFFFFFF",
}


@pytest.fixture
def editor(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.EDITOR, username="editor")


def bought(
    client: TestClient, token: str, tag: SyntheticTag | None = None, day: str = "2026-01-05"
) -> dict[str, Any]:
    """A spool scanned as Received, so known full; the scan's spool."""
    return scan(client, token, tag or SyntheticTag(), "received", scanned_at=at(day))["spool"]


def product_of(db: Session, spool_id: int) -> int:
    spool = db.get(Spool, spool_id)
    assert spool is not None
    return spool.product_id


def price_spool(editor: TestClient, spool_id: int, minor: int | None) -> None:
    response = editor.patch(
        f"/api/v1/spools/{spool_id}", json={"spool_price_minor": minor}, headers=CSRF
    )
    assert response.status_code == 200, response.text


def price_product(editor: TestClient, product_id: int, minor: int | None) -> None:
    response = editor.patch(
        f"/api/v1/products/{product_id}", json={"default_price_minor": minor}, headers=CSRF
    )
    assert response.status_code == 200, response.text


def cost(known: int, unpriced: int = 0, provisional: bool = True) -> dict[str, Any]:
    return {"known_minor": known, "unpriced_grams": unpriced, "provisional": provisional}


NO_COST = cost(0, 0, False)


def costs(found: dict[str, Any]) -> dict[str, dict[str, Any]]:
    """Each period's filament cost, by its start."""
    return {p["start"]: p["filament_cost"] for p in found["periods"]}


# --- Filament cost per period -----------------------------------------------------------------


def test_a_jobs_cost_is_its_grams_times_the_spools_price_per_gram(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    spool = bought(client, token, SyntheticTag(spool_weight_g=1000))
    price_spool(editor, spool["id"], 2000)
    job(db, spool["id"], at("2026-03-10"), ams_g=300)
    job(db, spool["id"], at("2026-04-05"), ams_g=150)

    found = stats(editor)

    # $20.00 for 1000 g: 2 cents a gram. The spool is still open.
    assert costs(found) == {
        "2026-01-01": NO_COST,
        "2026-02-01": NO_COST,
        "2026-03-01": cost(600),
        "2026-04-01": cost(300),
        "2026-05-01": NO_COST,
        "2026-06-01": NO_COST,
    }
    assert found["filament_cost"] == cost(900)


def test_a_spool_without_its_own_price_takes_its_products_default_price(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    spool = bought(client, token, SyntheticTag(spool_weight_g=500))
    price_product(editor, product_of(db, spool["id"]), 1500)
    job(db, spool["id"], at("2026-03-10"), ams_g=100)

    # $15.00 for 500 g: 3 cents a gram.
    assert stats(editor)["filament_cost"] == cost(300)


def test_a_spools_own_price_wins_over_the_default_price(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    spool = bought(client, token, SyntheticTag(spool_weight_g=1000))
    price_product(editor, product_of(db, spool["id"]), 3000)
    price_spool(editor, spool["id"], 1000)
    job(db, spool["id"], at("2026-03-10"), ams_g=100)

    assert stats(editor)["filament_cost"] == cost(100)


def test_grams_on_an_unpriced_spool_are_counted_apart_never_as_free(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    priced = bought(client, token, SyntheticTag(spool_weight_g=1000))
    price_spool(editor, priced["id"], 2000)
    job(db, priced["id"], at("2026-03-10"), ams_g=710)
    unpriced = bought(client, token, SyntheticTag(**PETG_HF))
    job(db, unpriced["id"], at("2026-03-12"), ams_g=85)

    found = stats(editor)

    # Shown as "$14.20 + 85 g with no price".
    assert costs(found)["2026-03-01"] == cost(1420, 85)
    assert found["filament_cost"] == cost(1420, 85)


def test_a_spool_with_no_net_weight_has_no_price_per_gram(
    client: TestClient, editor: TestClient, db: Session
) -> None:
    spool_id = seen_by_ams(db, None)
    spool = db.get(Spool, spool_id)
    assert spool is not None
    spool.net_weight_g = None
    db.commit()
    price_spool(editor, spool_id, 2000)
    job(db, spool_id, at("2026-03-10"), estimate_g=40)

    assert stats(editor)["filament_cost"] == cost(0, 40)


def test_changing_a_spools_price_changes_past_costs(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    spool = bought(client, token, SyntheticTag(spool_weight_g=1000))
    price_spool(editor, spool["id"], 2000)
    job(db, spool["id"], at("2026-03-10"), ams_g=500)
    assert stats(editor)["filament_cost"] == cost(1000)

    price_spool(editor, spool["id"], 3000)
    assert stats(editor)["filament_cost"] == cost(1500)

    price_spool(editor, spool["id"], None)
    assert stats(editor)["filament_cost"] == cost(0, 500)


def test_cost_follows_reconciliation_and_prices_unassigned_use(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    used = bought(client, token, SyntheticTag(spool_weight_g=1000))
    price_spool(editor, used["id"], 2000)
    job(db, used["id"], at("2026-03-10"), ams_g=800)
    empty(client, used["id"], "2026-03-20")
    ruined = bought(client, token, SyntheticTag(spool_weight_g=500))
    price_spool(editor, ruined["id"], 1000)
    empty(client, ruined["id"], "2026-05-03")

    found = costs(stats(editor))

    # Reconciled to the full 1000 g, and Empty, so no longer "about".
    assert found["2026-03-01"] == cost(2000, provisional=False)
    # The whole 500 g spool, as Unassigned use on the day it went Empty.
    assert found["2026-05-01"] == cost(1000, provisional=False)


# --- Use by product, filament line and material ------------------------------------------------


def catalog(db: Session) -> None:
    """PLA Basic, sold under Bambu code 10101 for material ID GFA00, and PETG HF."""
    db.add(CatalogBrand(uuid="bambu", name="Bambu Lab"))
    db.flush()
    for uuid, name, material in [("pla-basic", "PLA Basic", "PLA"), ("petg-hf", "PETG HF", "PETG")]:
        db.add(
            CatalogFilament(uuid=uuid, brand_uuid="bambu", position=0, name=name, material=material)
        )
    db.flush()
    db.add(
        CatalogVariant(
            uuid="jade",
            filament_uuid="pla-basic",
            position=0,
            name="Jade White",
            color_hex="F5F5F0",
        )
    )
    db.add(
        CatalogVariant(
            uuid="petg-white", filament_uuid="petg-hf", position=0, name="White", color_hex="FFFFFF"
        )
    )
    db.flush()
    db.add(
        CatalogSize(
            uuid="jade-1kg", variant_uuid="jade", filament_weight=1000, article_number="10101"
        )
    )
    db.add(BambuColorCode(bambu_code="10101", filament_id="GFA00", color_code="W0"))
    db.commit()


def used_by(rows: list[dict[str, Any]]) -> list[tuple[str, int, dict[str, Any]]]:
    """Each group's name, grams used and filament cost, in the order given."""
    return [(row["name"], row["grams_used"]["grams"], row["filament_cost"]) for row in rows]


def test_use_by_product_line_and_material(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    catalog(db)
    # PLA Basic by its tag's material ID; no catalog color matches its variant.
    black = bought(client, token, SyntheticTag(variant_id="A00-Z9", spool_weight_g=1000))
    price_spool(editor, black["id"], 2000)
    job(db, black["id"], at("2026-03-10"), ams_g=300)
    red = bought(client, token, SyntheticTag(variant_id="A00-Z8", color_rgba="FF0000FF"))
    job(db, red["id"], at("2026-03-11"), ams_g=100)
    # PETG HF by its catalog link.
    petg = bought(client, token, SyntheticTag(**PETG_HF))
    product = db.get(Product, product_of(db, petg["id"]))
    assert product is not None
    product.catalog_manual_uuid = "petg-white"
    db.commit()
    job(db, petg["id"], at("2026-03-12"), ams_g=200)
    # No known filament line: grouped under its material.
    unknown = bought(client, token, SyntheticTag(material_id="GFZ99", color_rgba="00FF00FF"))
    job(db, unknown["id"], at("2026-03-13"), ams_g=50)

    found = stats(editor)

    # Most used first.
    assert [
        (r["product"]["id"], r["grams_used"]["grams"], r["filament_cost"])
        for r in found["by_product"]
    ] == [
        (product_of(db, black["id"]), 300, cost(600)),
        (product_of(db, petg["id"]), 200, cost(0, 200)),
        (product_of(db, red["id"]), 100, cost(0, 100)),
        (product_of(db, unknown["id"]), 50, cost(0, 50)),
    ]
    assert used_by(found["by_line"]) == [
        ("PLA Basic", 400, cost(600, 100)),
        ("PETG HF", 200, cost(0, 200)),
        ("PLA", 50, cost(0, 50)),
    ]
    assert used_by(found["by_material"]) == [
        ("PLA", 450, cost(600, 150)),
        ("PETG", 200, cost(0, 200)),
    ]


def test_a_product_made_by_hand_groups_under_its_material(editor: TestClient, db: Session) -> None:
    body = {"display_name": "Spare TPU", "filament_type": "TPU", "color_rgba": "000000FF"}
    made = editor.post("/api/v1/products", json=body, headers=CSRF)
    assert made.status_code == 201, made.text
    spool = editor.post("/api/v1/spools", json={"product_id": made.json()["id"]}, headers=CSRF)
    assert spool.status_code == 201, spool.text
    job(db, spool.json()["id"], at("2026-03-10"), estimate_g=30)

    found = stats(editor)

    assert used_by(found["by_line"]) == [("TPU", 30, cost(0, 30))]


def test_use_by_product_counts_only_the_range_and_unassigned_use(
    client: TestClient, token: str, editor: TestClient, db: Session
) -> None:
    before = bought(client, token)
    job(db, before["id"], at("2025-12-31"), ams_g=300)
    ruined = bought(client, token, SyntheticTag(**PETG_HF, spool_weight_g=500))
    empty(client, ruined["id"], "2026-05-03")

    found = stats(editor)

    assert [r["product"]["id"] for r in found["by_product"]] == [product_of(db, ruined["id"])]
    assert used_by(found["by_material"]) == [("PETG", 500, cost(0, 500, False))]
