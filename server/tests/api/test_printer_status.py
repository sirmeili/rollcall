"""Printer status (#345): each printer's name, link status, current job and AMS slots with the
spool loaded in each, for scripts and for MCP's printer_status."""

import pytest
from api_helpers import INTERNET_CLIENT, admin, bearer, browser, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printer_status_helpers import add_printers
from sqlalchemy.orm import Session

from rollcall.domain.enums import Role

STATUS = "/api/v1/printers/status"


@pytest.fixture
def editor(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.EDITOR)


def test_a_printer_with_a_job_shows_it_and_its_slots_with_the_spool_in_each(
    app: FastAPI, editor: TestClient, db: Session
) -> None:
    printers = add_printers(app, db)

    _, p1s = editor.get(STATUS).json()  # listed by name: A1 mini, then P1S

    assert (p1s["id"], p1s["name"]) == (printers.printing.id, "P1S")
    assert (p1s["connection"], p1s["online"]) == ("connected", True)
    job = p1s["current_job"]
    assert (job["name"], job["state"], job["percent"]) == ("Cable clip", "printing", 78)
    assert (job["slot"]["ams_index"], job["slot"]["tray_index"]) == (0, 0)
    loaded, empty = p1s["slots"]
    assert (loaded["ams_index"], loaded["tray_index"], loaded["remaining_pct"]) == (0, 0, 78)
    assert loaded["spool"]["id"] == printers.printing.slots[0].spool_id
    assert loaded["spool"]["state"] == "open"
    assert loaded["spool"]["product"]["display_name"] == "PLA Basic #8E9089"
    assert (empty["tray_index"], empty["spool"], empty["filament_type"]) == (1, None, None)


def test_a_printer_with_no_job_has_no_current_job(
    app: FastAPI, editor: TestClient, db: Session
) -> None:
    printers = add_printers(app, db)

    a1, _ = editor.get(STATUS).json()

    assert (a1["id"], a1["name"]) == (printers.idle.id, "A1 mini")
    assert a1["connection"] == "disconnected"
    assert a1["current_job"] is None
    assert a1["slots"] == []


def test_printer_status_gives_no_printer_settings(
    app: FastAPI, editor: TestClient, db: Session
) -> None:
    add_printers(app, db)

    a1, _ = editor.get(STATUS).json()

    assert set(a1) == {
        "id",
        "name",
        "connection",
        "online",
        "last_report_at",
        "current_job",
        "slots",
    }


def test_a_machine_token_reads_printer_status_on_the_lan_only(
    app: FastAPI, client: TestClient
) -> None:
    made = client.post("/api/v1/tokens", json={"name": "Script", "role": "editor"}, headers=admin())
    token = made.json()["token"]
    outside = browser(app, INTERNET_CLIENT)

    assert client.get(STATUS, headers=bearer(token)).status_code == 200
    assert outside.get(STATUS, headers=bearer(token)).status_code == 403


def test_printer_status_is_in_the_api_docs(client: TestClient) -> None:
    paths = client.get("/openapi.json").json()["paths"]

    assert "get" in paths[STATUS]
