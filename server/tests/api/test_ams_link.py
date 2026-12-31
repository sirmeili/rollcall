"""What Review shows of AMS data: it lists spools the AMS reports at 0%."""

from datetime import UTC, datetime

import pytest
from api_helpers import shown_review
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Printer, Spool
from rollcall.printer.report import TrayReport
from rollcall.services.ams import ingest

UID = "A1B2C3D4E5F60718293A4B5C6D7E8F90"
T0 = datetime(2026, 11, 1, 9, 0, tzinfo=UTC)


def _from_ams(db: Session, *trays: TrayReport) -> None:
    printer = Printer(name="P1S", serial="01P00A000000001", host="192.168.1.40")
    db.add(printer)
    ingest(db, printer, list(trays), T0)
    db.commit()


def _spool(db: Session) -> Spool:
    db.expire_all()
    spool = db.scalar(select(Spool).where(Spool.tray_uid == UID))
    assert spool is not None
    return spool


@pytest.mark.parametrize("remaining", [0, 5])
def test_review_lists_spools_the_ams_reports_at_zero(
    client: TestClient, db: Session, remaining: int
) -> None:
    _from_ams(db, TrayReport(0, 0, UID, "GFA00", "PLA", None, "000000FF", remaining))

    likely = shown_review(client)["likely_empty"]

    assert likely == ([] if remaining else [_spool(db).id])
