"""The Printer page's data (#352), for Editors and Admins: each printer's current job, live
from its link, with the request it belongs to, each printer's Next to print request (#353),
and the recent print jobs, each with the request it belongs to (#355). A Viewer reads
neither (ADR-0017). The requests are read through the `JobRequestReader` wired in at start
(ADR-0020)."""

from datetime import datetime
from typing import Annotated

from fastapi import APIRouter, Query, Request
from pydantic import BaseModel, Field
from sqlalchemy import select
from sqlalchemy.orm import selectinload

from rollcall.api.print_job_requests import JobRequestOut, job_request_out
from rollcall.api.print_job_usage import UsageOut, usage_out
from rollcall.api.printers import ONLINE_WINDOW
from rollcall.auth import DbSession, Editor
from rollcall.db.models import Printer, PrinterSlot, Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.db.types import utcnow
from rollcall.domain.enums import JobState, PrintJobResult
from rollcall.printer.job_report import AmsSlot, JobReport
from rollcall.services.job_requests import JobRequestReader
from rollcall.services.print_jobs import RECENT_LIMIT, recent_jobs

router = APIRouter(tags=["print jobs"])

MAX_LIMIT = 200


class AmsSlotOut(BaseModel):
    ams_index: int = Field(description="0-3: AMS 1 to 4; 128 and up: AMS HT 1, 2...")
    tray_index: int = Field(description="0-based; shown as slot 1 to 4")


class SlotInUse(AmsSlotOut):
    color_rgba: str | None = Field(description="What the AMS reports loaded there")
    product_name: str | None = Field(description="The spool's product, when the AMS knows it")


class CurrentJob(BaseModel):
    id: int | None = Field(
        description="The print job recorded for it, to link it to a request; null until recorded"
    )
    name: str | None
    state: JobState
    percent: int | None = Field(description="0-100; null before the first layer")
    layer: int | None
    total_layers: int | None
    remaining_minutes: int | None
    slot: SlotInUse | None = Field(description="The AMS slot in use")
    request: JobRequestOut | None = Field(
        description="The print request the job belongs to, if any"
    )


class PrinterNow(BaseModel):
    id: int
    name: str
    online: bool = Field(description="Reported in the last 5 minutes")
    last_report_at: datetime | None
    current_job: CurrentJob | None = Field(
        description="The job as the printer last reported it, while the server has heard one"
    )
    next_to_print: JobRequestOut | None = Field(
        description="The request its next print job will belong to, if one is marked"
    )


class JobSlotOut(AmsSlotOut):
    spool_id: int | None = Field(description="The spool loaded there while the job ran")
    product_name: str | None
    color_rgba: str | None
    usage: UsageOut | None = Field(description="What the job used on that spool (#356)")


class PrintJobOut(BaseModel):
    id: int
    printer_id: int | None = Field(description="Null once the printer is removed")
    printer_name: str = Field(description="The printer's name as it was")
    name: str | None
    started_at: datetime
    ended_at: datetime | None
    result: PrintJobResult | None = Field(description="Null while it runs")
    result_corrected: bool = Field(description="Whether a person corrected its result")
    slots: list[JobSlotOut] = Field(description="The AMS slots it used")
    request: JobRequestOut | None = Field(
        description="The print request the job belongs to, if any"
    )


def _live(request: Request, printer_id: int) -> JobReport | None:
    manager = getattr(request.app.state, "printers", None)
    return manager.job(printer_id) if manager else None


def _slot_in_use(printer: Printer, slot: AmsSlot | None) -> SlotInUse | None:
    if slot is None:
        return None
    loaded = next((s for s in printer.slots if (s.ams_index, s.tray_index) == slot), None)
    spool = loaded.spool if loaded else None
    ams_index, tray_index = slot
    return SlotInUse(
        ams_index=ams_index,
        tray_index=tray_index,
        color_rgba=loaded.color_rgba if loaded else None,
        product_name=spool.product.display_name if spool else None,
    )


def _job_requests(request: Request) -> JobRequestReader:
    return request.app.state.job_request_reader


def _job_of(session: DbSession, printer: Printer, live: JobReport | None) -> int | None:
    """The recorded print job the live report is of: the printer's latest with its task."""
    if live is None or live.task_id is None:
        return None
    return session.scalar(
        select(PrintJob.id)
        .where(PrintJob.printer_id == printer.id, PrintJob.task_id == live.task_id)
        .order_by(PrintJob.started_at.desc(), PrintJob.id.desc())
        .limit(1)
    )


def _current(
    printer: Printer, live: JobReport | None, job_id: int | None, request: JobRequestOut | None
) -> CurrentJob | None:
    if live is None or live.state is None:
        return None
    return CurrentJob(
        id=job_id,
        name=live.name,
        state=JobState(live.state),
        percent=live.percent,
        layer=live.layer,
        total_layers=live.total_layers,
        remaining_minutes=live.remaining_minutes,
        slot=_slot_in_use(printer, live.slot),
        request=request,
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
    printers = list(session.scalars(query))
    live = {p.id: _live(request, p.id) for p in printers}
    jobs = {p.id: _job_of(session, p, live[p.id]) for p in printers}
    reader = _job_requests(request)
    marked = reader.next_to_print(session, [p.id for p in printers])
    linked = reader.linked(session, [j for j in jobs.values() if j is not None])
    return [
        PrinterNow(
            id=p.id,
            name=p.name,
            online=p.last_report_at is not None and now - p.last_report_at <= ONLINE_WINDOW,
            last_report_at=p.last_report_at,
            current_job=_current(
                p, live[p.id], jobs[p.id], job_request_out(linked.get(jobs[p.id] or 0))
            ),
            next_to_print=job_request_out(marked.get(p.id)),
        )
        for p in printers
    ]


def _job_slot(slot: PrintJobSlot) -> JobSlotOut:
    spool = slot.spool
    return JobSlotOut(
        ams_index=slot.ams_index,
        tray_index=slot.tray_index,
        spool_id=slot.spool_id,
        product_name=spool.product.display_name if spool else None,
        color_rgba=spool.product.color_rgba if spool else None,
        usage=usage_out(slot),
    )


def _job(job: PrintJob, request: JobRequestOut | None) -> PrintJobOut:
    return PrintJobOut(
        id=job.id,
        printer_id=job.printer_id,
        printer_name=job.printer_name,
        name=job.name,
        started_at=job.started_at,
        ended_at=job.ended_at,
        result=job.result,
        result_corrected=job.result_corrected,
        slots=[_job_slot(s) for s in job.slots],
        request=request,
    )


@router.get("/print-jobs", response_model=list[PrintJobOut])
def list_print_jobs(
    request: Request,
    _: Editor,
    session: DbSession,
    printer_id: int | None = None,
    limit: Annotated[int, Query(ge=1, le=MAX_LIMIT)] = RECENT_LIMIT,
) -> list[PrintJobOut]:
    """Print jobs, newest first: every printer's, or one printer's, each with the request
    it belongs to."""
    jobs = recent_jobs(session, printer_id=printer_id, limit=limit)
    linked = _job_requests(request).linked(session, [j.id for j in jobs])
    return [_job(j, job_request_out(linked.get(j.id))) for j in jobs]
