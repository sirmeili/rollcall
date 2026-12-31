"""Print jobs set up as rows, the way the printer link leaves them, and the spools they used."""

from datetime import UTC, datetime, timedelta

from api_helpers import scan
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session

from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import PrintJobResult


def at(day: str, hour: int = 12) -> datetime:
    return datetime.fromisoformat(day).replace(hour=hour, tzinfo=UTC)


def received(client: TestClient, token: str, day: str = "2026-01-05", weight: int = 1000) -> int:
    """A spool scanned as Received: known full."""
    tag = SyntheticTag(spool_weight_g=weight)
    return scan(client, token, tag, "received", scanned_at=at(day))["spool"]["id"]


def job(
    db: Session,
    spool_id: int,
    ended: datetime | None,
    *,
    ams_g: int | None = None,
    estimate_g: int | None = None,
    start_pct: int | None = None,
    result: PrintJobResult | None = PrintJobResult.FINISHED,
) -> int:
    """A print job that used the spool and ended at `ended` (None: still running)."""
    start = (ended or datetime.now(UTC)) - timedelta(hours=1)
    printed = PrintJob(
        printer_name="P1S",
        task_id=f"task-{start.timestamp()}-{spool_id}",
        name="Cable clip",
        started_at=start,
        ended_at=ended,
        result=result if ended is not None else None,
    )
    printed.slots.append(
        PrintJobSlot(
            ams_index=0,
            tray_index=0,
            spool_id=spool_id,
            start_pct=start_pct,
            ams_g=ams_g,
            estimate_g=estimate_g,
        )
    )
    db.add(printed)
    db.commit()
    return printed.id
