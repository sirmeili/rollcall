"""Helpers for the Next to print tests (#353): printers, Queued requests, marking, and print
jobs linked to requests."""

from typing import Any

from api_helpers import CSRF
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from request_helpers import REQUESTS, approve, submitted

from rollcall.db.models import Printer
from rollcall.db.request_models import PrintRequest, RequestPrintJob
from rollcall.print_requests import pipeline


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


def link(app: FastAPI, request_id: int, job_id: int) -> None:
    """Link a print job to the request's current attempt, without what follows from it: the
    Rust front door links them, and its tests are in `server-rs/tests/print_job_fixes.rs`."""
    with app.state.session_factory() as session:
        request = session.get_one(PrintRequest, request_id)
        request.print_jobs.append(
            RequestPrintJob(print_job_id=job_id, attempt=pipeline.attempt(request))
        )
        session.commit()
