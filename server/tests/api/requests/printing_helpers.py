"""Helpers for the Next to print tests (#353): printers, Queued requests, marking, and the
printer link fed captured reports with Print Requests wired in."""

import hashlib
import json
import re
from datetime import UTC, datetime, timedelta
from pathlib import Path
from typing import Any

from api_helpers import CSRF
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from request_helpers import REQUESTS, approve, submitted
from sqlalchemy import select

from rollcall.config import PrinterConfig
from rollcall.db.models import Printer
from rollcall.db.print_job_models import PrintJob
from rollcall.db.request_models import PrintRequest, RequestPrintJob
from rollcall.print_requests import pipeline
from rollcall.printer.link import PrinterLink

REPORTS = Path(__file__).parents[2] / "printer" / "reports"
REDACTED_UID = re.compile(r'"tray_uuid": "(redacted-[0-9a-f]+)"')
T0 = datetime(2026, 11, 29, 9, 0, tzinfo=UTC)


def add_printer(app: FastAPI, name: str, serial: str) -> int:
    """A printer with no access code, so the server never connects to it."""
    with app.state.session_factory() as session:
        printer = Printer(name=name, serial=serial, host="192.168.1.40", port=8883)
        session.add(printer)
        session.commit()
        return printer.id


def remove_printer(app: FastAPI, printer_id: int) -> None:
    with app.state.session_factory() as session:
        session.delete(session.get_one(Printer, printer_id))
        session.commit()


def queued(sam: TestClient, frank: TestClient, product_id: int, grams: int = 10) -> int:
    """A request of sam's for the product, approved and covered: Queued. Its ID."""
    created = submitted(sam, choices=[{"product_id": product_id, "note": ""}])
    response = approve(frank, created, grams)
    assert response.json()["status"] == "queued", response.text
    return created["id"]


def read(user: TestClient, request_id: int) -> dict[str, Any]:
    response = user.get(f"{REQUESTS}/{request_id}")
    assert response.status_code == 200, response.text
    return response.json()


def mark(
    user: TestClient,
    request_id: int,
    printer_id: int,
    job_count: int | None = None,
    from_status: str = "queued",
) -> Response:
    body: dict[str, Any] = {"from_status": from_status, "printer_id": printer_id}
    if job_count is not None:
        body["job_count"] = job_count
    return user.post(f"{REQUESTS}/{request_id}/next-to-print", json=body, headers=CSRF)


def marked(user: TestClient, request_id: int, printer_id: int, job_count: int = 1) -> None:
    response = mark(user, request_id, printer_id, job_count)
    assert response.status_code == 200, response.text


def set_job_count(
    user: TestClient, request_id: int, job_count: int, from_status: str = "queued"
) -> Response:
    return user.put(
        f"{REQUESTS}/{request_id}/job-count",
        json={"from_status": from_status, "job_count": job_count},
        headers=CSRF,
    )


def _hex_uid(redacted: str) -> str:
    return hashlib.md5(redacted.encode(), usedforsecurity=False).hexdigest().upper()


def capture(name: str) -> list[str]:
    """A captured P1S print's reports, one per line, with real-looking tray UIDs."""
    lines = (REPORTS / f"{name}.jsonl").read_text(encoding="utf-8").splitlines()
    return [
        REDACTED_UID.sub(lambda m: f'"tray_uuid": "{_hex_uid(m.group(1))}"', line)
        for line in lines
        if line.strip()
    ]


def _state(line: str) -> str | None:
    return json.loads(line)["print"].get("gcode_state")


PAUSED = capture("p1s-print-paused")
STOPPED = capture("p1s-print-stopped")
# Each capture begins on the previous job's FINISH. Its own job starts at PREPARE.
_PAUSED_START = next(i for i, line in enumerate(PAUSED) if _state(line) == "PREPARE")
_PAUSED_END = next(
    i for i, line in enumerate(PAUSED) if i > _PAUSED_START and _state(line) == "FINISH"
)
_STOPPED_START = next(i for i, line in enumerate(STOPPED) if _state(line) == "PREPARE")
_STOPPED_END = next(i for i, line in enumerate(STOPPED) if _state(line) == "FAILED")
# The reports before the job, up to and through its start, and from its end.
FINISHED_UNTIL_RUNNING = PAUSED[: _PAUSED_START + 1]
FINISHED_ENDING = PAUSED[_PAUSED_START + 1 :]
FAILED_UNTIL_RUNNING = STOPPED[: _STOPPED_START + 1]
FAILED_ENDING = STOPPED[_STOPPED_START + 1 :]


def _with_task(lines: list[str], old: str, new: str) -> list[str]:
    return [line.replace(old, new) for line in lines]


PAUSED_TASK = "1503548827"


def finished_print(task: str) -> tuple[list[str], list[str]]:
    """The paused-and-finished capture as a job with its own task ID: the reports until it
    is running, then the rest, to its finish."""
    return (
        _with_task(FINISHED_UNTIL_RUNNING, PAUSED_TASK, task),
        _with_task(FINISHED_ENDING, PAUSED_TASK, task),
    )


def without_ams(lines: list[str]) -> list[str]:
    """The reports with their AMS left out, so they change no stock."""
    found = []
    for line in lines:
        message = json.loads(line)
        message["print"].pop("ams", None)
        message["print"].pop("vt_tray", None)
        found.append(json.dumps(message))
    return found


class Feed:
    """A printer link's report handler, with the app's sessions (and so Print Requests'
    reaction to print jobs), a second of the link's clock per report."""

    def __init__(self, app: FastAPI, printer_id: int, name: str, serial: str) -> None:
        self.now = T0
        config = PrinterConfig(
            name=name, host="192.168.1.40", port=8883, serial=serial, access_code="x" * 8
        )
        self.link = PrinterLink(
            config, printer_id, app.state.session_factory, clock=lambda: self.now
        )

    def play(self, lines: list[str]) -> None:
        for line in lines:
            self.now += timedelta(seconds=1)
            self.link.handle(line)


def latest_job(app: FastAPI) -> int:
    """The ID of the newest print job."""
    query = select(PrintJob.id).order_by(PrintJob.started_at.desc(), PrintJob.id.desc())
    with app.state.session_factory() as session:
        found = session.scalars(query).first()
        assert found is not None
        return found


def link(app: FastAPI, request_id: int, job_id: int) -> None:
    """Link a print job to the request's current attempt, without what follows from it: the
    Rust front door links them, and its tests are in `server-rs/tests/print_job_fixes.rs`."""
    with app.state.session_factory() as session:
        request = session.get_one(PrintRequest, request_id)
        request.print_jobs.append(
            RequestPrintJob(print_job_id=job_id, attempt=pipeline.attempt(request))
        )
        session.commit()
