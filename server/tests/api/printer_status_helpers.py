"""Printers for the printer status tests: a P1S printing from slot 1 with slot 2 empty, and an
A1 mini with no job, behind a fake link manager."""

from dataclasses import dataclass
from datetime import timedelta

from fastapi import FastAPI
from sqlalchemy.orm import Session

from rollcall.db.models import Printer
from rollcall.db.types import utcnow
from rollcall.printer.job_report import JobReport
from rollcall.printer.link import LinkState, LinkStatus
from rollcall.printer.report import TrayReport
from rollcall.services.ams import ingest

GRAY = "A1B2C3D4E5F60718293A4B5C6D7E8F90"
PRINTING = JobReport(
    task_id="1503548827",
    state="printing",
    name="Cable clip",
    percent=78,
    layer=18,
    total_layers=40,
    remaining_minutes=2,
    slot=(0, 0),
)


class FakeManager:
    def __init__(self, statuses: dict[int, LinkStatus], jobs: dict[int, JobReport]) -> None:
        self._statuses = statuses
        self._jobs = jobs

    def status(self, printer_id: int) -> LinkStatus | None:
        return self._statuses.get(printer_id)

    def job(self, printer_id: int) -> JobReport | None:
        return self._jobs.get(printer_id)


@dataclass(frozen=True)
class Printers:
    printing: Printer
    idle: Printer


def _printer(db: Session, name: str, serial: str, trays: list[TrayReport]) -> Printer:
    printer = Printer(
        name=name,
        serial=serial,
        host="192.168.1.40",
        port=8883,
        last_report_at=utcnow() - timedelta(minutes=1),
    )
    db.add(printer)
    ingest(db, printer, trays, utcnow())
    return printer


def add_printers(app: FastAPI, db: Session) -> Printers:
    """P1S, connected, printing Cable clip from slot 1 (Gray PLA), slot 2 empty. A1 mini,
    disconnected, with no job and nothing reported in its AMS."""
    p1s = _printer(
        db,
        "P1S",
        "01P00A1",
        [TrayReport(0, 0, GRAY, "GFA00", "PLA", "PLA Basic", "8E9089FF", 78), TrayReport(0, 1)],
    )
    a1 = _printer(db, "A1 mini", "01P00A2", [])
    db.commit()
    app.state.printers = FakeManager(
        {
            p1s.id: LinkStatus(LinkState.CONNECTED, utcnow()),
            a1.id: LinkStatus(LinkState.DISCONNECTED, utcnow()),
        },
        {p1s.id: PRINTING},
    )
    return Printers(printing=p1s, idle=a1)
