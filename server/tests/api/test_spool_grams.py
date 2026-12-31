"""Net weight and grams left on spools (#160), set from the AMS."""

from datetime import UTC, datetime

import pytest
from api_helpers import listed_spools
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session
from stock_helpers import Roll, add_product, link, scan, set_grams_left

from rollcall.db.catalog_models import (
    CatalogBrand,
    CatalogFilament,
    CatalogSize,
    CatalogVariant,
)
from rollcall.db.models import Printer
from rollcall.printer.report import TrayReport
from rollcall.services.ams import ingest

T0 = datetime(2026, 11, 1, 9, 0, tzinfo=UTC)


UID = "A1B2C3D4E5F60718293A4B5C6D7E8F90"


def _ams_reports(db: Session, pct: int | None, when: datetime = T0) -> None:
    printer = db.scalar(select(Printer)) or Printer(
        name="P1S", serial="01P00A000000001", host="192.168.1.40"
    )
    db.add(printer)
    ingest(db, printer, [TrayReport(0, 0, UID, "GFA00", "PLA", "PLA Basic", "000000FF", pct)], when)
    db.commit()


def _scanned(client: TestClient, token: str, weight: int = 750) -> int:
    tag = Roll(spool_weight_g=weight, tray_uid=UID)
    return scan(client, token, tag, "received")["spool"]["id"]


def test_an_ams_report_sets_grams_left_from_the_remaining_pct(
    client: TestClient, token: str, db: Session
) -> None:
    _scanned(client, token)

    _ams_reports(db, 40)

    [detail] = listed_spools(client)
    assert (detail["state"], detail["net_weight_g"], detail["grams_left_g"]) == ("open", 750, 300)


def test_the_latest_ams_report_wins_over_a_hand_figure(
    client: TestClient, token: str, db: Session
) -> None:
    spool_id = _scanned(client, token)
    _ams_reports(db, 40)
    set_grams_left(client, spool_id, 500, net_weight_g=750)

    _ams_reports(db, 20)

    [spool] = listed_spools(client)
    assert spool["grams_left_g"] == 150


def test_a_spool_the_ams_sees_first_takes_the_fallback_net_weight(
    client: TestClient, db: Session
) -> None:
    _ams_reports(db, 50)

    [row] = listed_spools(client)
    assert (row["net_weight_g"], row["grams_left_g"]) == (1000, 500)


def test_a_spool_the_ams_sees_first_without_a_remaining_pct_has_unknown_grams_left(
    client: TestClient, db: Session
) -> None:
    _ams_reports(db, None)

    [row] = listed_spools(client)
    assert (row["state"], row["net_weight_g"], row["grams_left_g"]) == ("open", 1000, None)


@pytest.mark.parametrize(
    ("sizes", "weight"),
    [([500.0], 500), ([500.0, 250.0], 1000), ([500.0, 500.0], 500)],
)
def test_the_fallback_is_the_weight_its_catalog_color_is_sold_in_if_there_is_one(
    client: TestClient, db: Session, sizes: list[float], weight: int
) -> None:
    db.add(CatalogBrand(uuid="b", name="Bambu Lab", moved_from=[]))
    db.flush()
    db.add(CatalogFilament(uuid="f", brand_uuid="b", position=0, name="PLA Basic", material="PLA"))
    db.flush()
    db.add(CatalogVariant(uuid="v", filament_uuid="f", position=0, name="Black", color_hex="0"))
    db.flush()
    db.add_all(
        CatalogSize(uuid=f"s{n}", variant_uuid="v", filament_weight=size)
        for n, size in enumerate(sizes)
    )
    db.commit()
    link(client, add_product(client, "Black", "000000FF", material_id="GFA00"), "v")

    _ams_reports(db, 50)

    [row] = listed_spools(client)
    assert (row["net_weight_g"], row["grams_left_g"]) == (weight, weight // 2)
