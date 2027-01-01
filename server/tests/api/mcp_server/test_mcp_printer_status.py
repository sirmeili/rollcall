"""printer_status (#345) over MCP: each printer with its AMS slots. The printer link is the Rust
front door's, so here no printer is connected or has a current job, until the MCP endpoint moves
(#460). The printer status route is tested in `server-rs/tests/printer_jobs.rs`."""

from datetime import timedelta

from fastapi.testclient import TestClient
from mcp_helpers import call_tool, machine_token, tool_error, tool_names
from sqlalchemy.orm import Session
from stock_helpers import Roll, scan

from rollcall.db.models import Printer, PrinterSlot
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role

GRAY = "8E9089FF"


def _add_printers(db: Session, spool_id: int) -> None:
    """A P1S with a spool in slot 1 and slot 2 empty, heard a minute ago, and an A1 mini never
    heard."""
    p1s = Printer(
        name="P1S",
        serial="01P00A1",
        host="192.168.1.40",
        port=8883,
        last_report_at=utcnow() - timedelta(minutes=1),
    )
    p1s.slots = [
        PrinterSlot(
            ams_index=0,
            tray_index=0,
            spool_id=spool_id,
            filament_type="PLA",
            color_rgba=GRAY,
            remaining_pct=78,
        ),
        PrinterSlot(ams_index=0, tray_index=1),
    ]
    db.add_all([p1s, Printer(name="A1 mini", serial="01P00A2", host="192.168.1.41", port=8883)])
    db.commit()


def test_printer_status_gives_each_printer_with_its_slots(
    client: TestClient, token: str, db: Session
) -> None:
    spool = scan(client, token, Roll(color_rgba=GRAY), "received")["spool"]
    _add_printers(db, spool["id"])
    agent = machine_token(client, Role.EDITOR)

    a1, p1s = call_tool(client, agent, "printer_status", {})

    assert (a1["name"], a1["online"], a1["last_report_at"], a1["slots"]) == (
        "A1 mini",
        False,
        None,
        [],
    )
    assert (p1s["name"], p1s["online"]) == ("P1S", True)
    assert [printer["connection"] for printer in (a1, p1s)] == ["not_configured"] * 2
    assert [printer["current_job"] for printer in (a1, p1s)] == [None, None]
    loaded, empty = p1s["slots"]
    assert (loaded["ams_index"], loaded["tray_index"], loaded["remaining_pct"]) == (0, 0, 78)
    assert (loaded["spool"]["id"], loaded["spool"]["state"]) == (spool["id"], "sealed")
    assert empty["spool"] is None


def test_a_viewer_token_is_not_offered_printer_status(client: TestClient) -> None:
    assert "printer_status" not in tool_names(client, machine_token(client, Role.VIEWER))


def test_a_viewer_token_is_refused_printer_status(client: TestClient) -> None:
    agent = machine_token(client, Role.VIEWER)

    result = tool_error(client, agent, "printer_status", {})

    assert result == "requires the editor role"
