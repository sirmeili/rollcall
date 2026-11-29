"""The Printer page's data (#352): each printer's current job, live from its link, and the
recent print jobs, for Editors and Admins only."""

from datetime import timedelta

import pytest
from api_helpers import signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session

from rollcall.db.models import Printer
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.db.types import utcnow
from rollcall.domain.enums import PrintJobResult, Role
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


def add_printer(db: Session, name: str, serial: str, *, seen_minutes_ago: float = 1) -> Printer:
    printer = Printer(
        name=name,
        serial=serial,
        host="192.168.1.40",
        port=8883,
        last_report_at=utcnow() - timedelta(minutes=seen_minutes_ago),
    )
    db.add(printer)
    ingest(
        db, printer, [TrayReport(0, 0, GRAY, "GFA00", "PLA", "PLA Basic", "8E9089FF", 78)], utcnow()
    )
    db.commit()
    return printer


def add_job(
    db: Session,
    printer: Printer,
    name: str,
    started_minutes_ago: float,
    result: PrintJobResult | None,
) -> PrintJob:
    started = utcnow() - timedelta(minutes=started_minutes_ago)
    job = PrintJob(
        printer_id=printer.id,
        printer_name=printer.name,
        task_id=name,
        name=name,
        started_at=started,
        ended_at=started + timedelta(minutes=10) if result else None,
        result=result,
        slots=[PrintJobSlot(ams_index=0, tray_index=0, spool_id=printer.slots[0].spool_id)],
    )
    db.add(job)
    db.commit()
    return job


@pytest.fixture
def editor(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.EDITOR)


def test_each_printer_shows_its_current_job_live_from_its_link(
    app: FastAPI, editor: TestClient, db: Session
) -> None:
    printer = add_printer(db, "P1S", "01P00A1")
    app.state.printers = FakeManager(
        {printer.id: LinkStatus(LinkState.CONNECTED, utcnow())}, {printer.id: PRINTING}
    )

    [body] = editor.get("/api/v1/printers/current-jobs").json()

    assert (body["id"], body["name"], body["online"]) == (printer.id, "P1S", True)
    assert body["last_report_at"] is not None
    job = body["current_job"]
    assert (job["name"], job["state"], job["percent"]) == ("Cable clip", "printing", 78)
    assert (job["layer"], job["total_layers"], job["remaining_minutes"]) == (18, 40, 2)
    slot = job["slot"]
    assert (slot["ams_index"], slot["tray_index"], slot["color_rgba"]) == (0, 0, "8E9089FF")
    assert slot["product_name"] == "PLA Basic #8E9089"


def test_a_printer_with_no_job_reported_has_no_current_job(
    app: FastAPI, editor: TestClient, db: Session
) -> None:
    add_printer(db, "P1S", "01P00A1")
    app.state.printers = FakeManager({}, {})

    [body] = editor.get("/api/v1/printers/current-jobs").json()

    assert body["current_job"] is None


def test_a_printer_whose_link_is_down_shows_its_last_report(
    app: FastAPI, editor: TestClient, db: Session
) -> None:
    printer = add_printer(db, "P1S", "01P00A1", seen_minutes_ago=30)
    app.state.printers = FakeManager(
        {printer.id: LinkStatus(LinkState.DISCONNECTED, utcnow())}, {printer.id: PRINTING}
    )

    [body] = editor.get("/api/v1/printers/current-jobs").json()

    assert body["online"] is False
    assert body["last_report_at"] is not None
    assert body["current_job"]["state"] == "printing"


def test_printers_are_listed_by_name(app: FastAPI, editor: TestClient, db: Session) -> None:
    add_printer(db, "X1C", "01P00A2")
    add_printer(db, "A1 mini", "01P00A1")

    names = [p["name"] for p in editor.get("/api/v1/printers/current-jobs").json()]

    assert names == ["A1 mini", "X1C"]


def test_recent_jobs_are_newest_first_with_their_slots_spools(
    editor: TestClient, db: Session
) -> None:
    printer = add_printer(db, "P1S", "01P00A1")
    add_job(db, printer, "Older", 60, PrintJobResult.FINISHED)
    add_job(db, printer, "Running", 5, None)
    add_job(db, printer, "Stopped", 30, PrintJobResult.FAILED)

    jobs = editor.get("/api/v1/print-jobs").json()

    assert [(j["name"], j["result"]) for j in jobs] == [
        ("Running", None),
        ("Stopped", "failed"),
        ("Older", "finished"),
    ]
    running = jobs[0]
    assert (running["printer_id"], running["printer_name"]) == (printer.id, "P1S")
    assert running["ended_at"] is None and running["started_at"] is not None
    [slot] = running["slots"]
    assert (slot["ams_index"], slot["tray_index"]) == (0, 0)
    assert slot["spool_id"] == printer.slots[0].spool_id
    assert (slot["product_name"], slot["color_rgba"]) == ("PLA Basic #8E9089", "8E9089FF")


def test_recent_jobs_can_be_filtered_by_printer(editor: TestClient, db: Session) -> None:
    p1s = add_printer(db, "P1S", "01P00A1")
    x1c = add_printer(db, "X1C", "01P00A2")
    add_job(db, p1s, "On the P1S", 10, PrintJobResult.FINISHED)
    add_job(db, x1c, "On the X1C", 5, PrintJobResult.END_NOT_SEEN)

    jobs = editor.get("/api/v1/print-jobs", params={"printer_id": x1c.id}).json()

    assert [(j["name"], j["result"]) for j in jobs] == [("On the X1C", "end_not_seen")]


def test_a_removed_printers_jobs_keep_its_name(
    app: FastAPI, editor: TestClient, db: Session
) -> None:
    admin = signed_in(app, Role.ADMIN, username="admin")
    printer = add_printer(db, "Old Ender", "01P00A1")
    add_job(db, printer, "Test tower", 10, PrintJobResult.FINISHED)

    assert (
        admin.delete(
            f"/api/v1/printers/{printer.id}", headers={"X-Requested-With": "rollcall"}
        ).status_code
        == 204
    )

    [job] = editor.get("/api/v1/print-jobs").json()
    assert (job["printer_id"], job["printer_name"], job["name"]) == (
        None,
        "Old Ender",
        "Test tower",
    )


@pytest.mark.parametrize("path", ["/api/v1/printers/current-jobs", "/api/v1/print-jobs"])
def test_viewers_cannot_read_the_printer_page(app: FastAPI, db: Session, path: str) -> None:
    printer = add_printer(db, "P1S", "01P00A1")
    add_job(db, printer, "Secret", 10, PrintJobResult.FINISHED)
    viewer = signed_in(app, Role.VIEWER)

    assert viewer.get(path).status_code == 403


def test_admins_can_read_the_printer_page(app: FastAPI, db: Session) -> None:
    printer = add_printer(db, "P1S", "01P00A1")
    add_job(db, printer, "Clip", 10, PrintJobResult.FINISHED)
    admin = signed_in(app, Role.ADMIN)

    assert admin.get("/api/v1/printers/current-jobs").status_code == 200
    assert [j["name"] for j in admin.get("/api/v1/print-jobs").json()] == ["Clip"]
