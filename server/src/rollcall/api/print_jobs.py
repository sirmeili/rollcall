"""The Printer page's data (#352), for Editors and Admins: each printer's current job, live
from its link, and the recent print jobs. A Viewer reads neither (ADR-0017)."""

from datetime import datetime
from typing import Annotated

from fastapi import APIRouter, Query, Request
from pydantic import BaseModel, Field
from sqlalchemy import select
from sqlalchemy.orm import selectinload

from rollcall.api.printers import ONLINE_WINDOW
from rollcall.auth import DbSession, Editor
from rollcall.db.models import Printer, PrinterSlot, Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.db.types import utcnow
from rollcall.printer.job_report import JobReport
from rollcall.services.print_jobs import RECENT_LIMIT, recent_jobs

router = APIRouter(tags=["print jobs"])

MAX_LIMIT = 200


class SlotInUse(BaseModel):
    ams_index: int = Field(description="0-3: AMS 1 to 4; 128 and up: AMS HT 1, 2...")
    tray_index: int = Field(description="0-based; shown as slot 1 to 4")
    color_rgba: str | None = Field(description="What the AMS reports loaded there")
    product_name: str | None = Field(description="The spool's product, when the AMS knows it")


class CurrentJob(BaseModel):
    name: str | None
    state: str = Field(description="preparing, printing, paused, finished or failed")
    percent: int | None = Field(description="0-100; null before the first layer")
    layer: int | None
    total_layers: int | None
    remaining_minutes: int | None
    slot: SlotInUse | None = Field(description="The AMS slot in use")


class PrinterNow(BaseModel):
    id: int
    name: str
    online: bool = Field(description="Reported in the last 5 minutes")
    last_report_at: datetime | None
    current_job: CurrentJob | None = Field(
        description="The job as the printer last reported it, while the server has heard one"
    )


class JobSlotOut(BaseModel):
    ams_index: int
    tray_index: int
    spool_id: int | None = Field(description="The spool loaded there while the job ran")
    product_name: str | None
    color_rgba: str | None


class PrintJobOut(BaseModel):
    id: int
    printer_id: int | None = Field(description="Null once the printer is removed")
    printer_name: str = Field(description="The printer's name as it was")
    name: str | None
    started_at: datetime
    ended_at: datetime | None
    result: str | None = Field(description="finished, failed or end_not_seen; null while running")
    slots: list[JobSlotOut] = Field(description="The AMS slots it used")


def _live(request: Request, printer_id: int) -> JobReport | None:
    manager = getattr(request.app.state, "printers", None)
    return manager.job(printer_id) if manager else None


def _slot_in_use(printer: Printer, slot: tuple[int, int] | None) -> SlotInUse | None:
    if slot is None:
        return None
    loaded = next((s for s in printer.slots if (s.ams_index, s.tray_index) == slot), None)
    spool = loaded.spool if loaded else None
    return SlotInUse(
        ams_index=slot[0],
        tray_index=slot[1],
        color_rgba=loaded.color_rgba if loaded else None,
        product_name=spool.product.display_name if spool else None,
    )


def _current(printer: Printer, live: JobReport | None) -> CurrentJob | None:
    if live is None or live.state is None:
        return None
    return CurrentJob(
        name=live.name,
        state=live.state,
        percent=live.percent,
        layer=live.layer,
        total_layers=live.total_layers,
        remaining_minutes=live.remaining_minutes,
        slot=_slot_in_use(printer, live.slot),
    )


@router.get("/printers/current-jobs", response_model=list[PrinterNow])
def current_jobs(request: Request, _: Editor, session: DbSession) -> list[PrinterNow]:
    query = (
        select(Printer)
        .options(
            selectinload(Printer.slots).selectinload(PrinterSlot.spool).selectinload(Spool.product)
        )
        .order_by(Printer.name, Printer.id)
    )
    now = utcnow()
    return [
        PrinterNow(
            id=p.id,
            name=p.name,
            online=p.last_report_at is not None and now - p.last_report_at <= ONLINE_WINDOW,
            last_report_at=p.last_report_at,
            current_job=_current(p, _live(request, p.id)),
        )
        for p in session.scalars(query)
    ]


def _job_slot(slot: PrintJobSlot) -> JobSlotOut:
    spool = slot.spool
    return JobSlotOut(
        ams_index=slot.ams_index,
        tray_index=slot.tray_index,
        spool_id=slot.spool_id,
        product_name=spool.product.display_name if spool else None,
        color_rgba=spool.product.color_rgba if spool else None,
    )


def _job(job: PrintJob) -> PrintJobOut:
    return PrintJobOut(
        id=job.id,
        printer_id=job.printer_id,
        printer_name=job.printer_name,
        name=job.name,
        started_at=job.started_at,
        ended_at=job.ended_at,
        result=job.result.value if job.result else None,
        slots=[_job_slot(s) for s in job.slots],
    )


@router.get("/print-jobs", response_model=list[PrintJobOut])
def list_print_jobs(
    _: Editor,
    session: DbSession,
    printer_id: int | None = None,
    limit: Annotated[int, Query(ge=1, le=MAX_LIMIT)] = RECENT_LIMIT,
) -> list[PrintJobOut]:
    """Print jobs, newest first: every printer's, or one printer's."""
    return [_job(j) for j in recent_jobs(session, printer_id=printer_id, limit=limit)]
