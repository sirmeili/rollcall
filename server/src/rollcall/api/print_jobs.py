"""The Printer page's data (#352), for Editors and Admins: each printer's current job, live
from its link, with the request it belongs to, and each printer's Next to print request (#353).
Printer status (#345) gives each printer's current job beside its AMS slots, for scripts and
MCP. A Viewer reads none of them (ADR-0017). The requests are read through the
`JobRequestReader` wired in at start (ADR-0020).

The recent print jobs and whose use each is are the Rust front door's
(`server-rs/src/print_jobs/`).
"""

from datetime import datetime

from fastapi import APIRouter, Request
from pydantic import BaseModel, Field
from sqlalchemy import select
from sqlalchemy.orm import Session, selectinload

from rollcall.api.print_job_requests import JobRequestOut, job_request_out
from rollcall.api.printers import (
    Connection,
    SlotOut,
    connection,
    is_online,
    link_status,
    slot_out,
)
from rollcall.auth import DbSession, Editor
from rollcall.db.models import Printer, PrinterSlot, Spool
from rollcall.db.types import utcnow
from rollcall.domain.enums import JobState
from rollcall.printer.job_report import AmsSlot, JobReport
from rollcall.services.job_requests import JobRequest, JobRequestReader
from rollcall.services.print_jobs import recorded_job

router = APIRouter(tags=["print jobs"])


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


class PrinterStatus(BaseModel):
    id: int
    name: str
    connection: Connection = Field(
        description="The printer's link: starting, connected, disconnected, pin_mismatch, "
        "or not_configured"
    )
    online: bool = Field(description="Reported in the last 5 minutes")
    last_report_at: datetime | None
    current_job: CurrentJob | None = Field(
        description="The job as the printer last reported it, while the server has heard one"
    )
    slots: list[SlotOut] = Field(description="Its AMS slots, each with the spool loaded there")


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


def _linked_to(linked: dict[int, JobRequest], job_id: int | None) -> JobRequestOut | None:
    """The request a recorded print job belongs to; None for one not yet recorded."""
    return None if job_id is None else job_request_out(linked.get(job_id))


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


def _printers(session: Session) -> list[Printer]:
    """Every printer by name, with its slots' spools and their products."""
    query = (
        select(Printer)
        .options(
            selectinload(Printer.slots).selectinload(PrinterSlot.spool).selectinload(Spool.product)
        )
        .order_by(Printer.name, Printer.id)
    )
    return list(session.scalars(query))


def _current_jobs(
    request: Request, session: Session, printers: list[Printer]
) -> dict[int, CurrentJob | None]:
    """Each printer's current job, by printer ID, with the request it belongs to."""
    live = {p.id: _live(request, p.id) for p in printers}
    jobs = {p.id: recorded_job(session, p.id, live[p.id]) for p in printers}
    linked = _job_requests(request).linked(session, [j for j in jobs.values() if j is not None])
    return {
        p.id: _current(p, live[p.id], jobs[p.id], _linked_to(linked, jobs[p.id])) for p in printers
    }


@router.get("/printers/current-jobs", response_model=list[PrinterNow])
def current_jobs(request: Request, _: Editor, session: DbSession) -> list[PrinterNow]:
    now = utcnow()
    printers = _printers(session)
    current = _current_jobs(request, session, printers)
    marked = _job_requests(request).next_to_print(session, [p.id for p in printers])
    return [
        PrinterNow(
            id=p.id,
            name=p.name,
            online=is_online(p, now),
            last_report_at=p.last_report_at,
            current_job=current[p.id],
            next_to_print=job_request_out(marked.get(p.id)),
        )
        for p in printers
    ]


@router.get("/printers/status", response_model=list[PrinterStatus])
def printer_status(request: Request, _: Editor, session: DbSession) -> list[PrinterStatus]:
    """Each printer, by name: its link status, current job and AMS slots with the spool
    loaded in each."""
    now = utcnow()
    printers = _printers(session)
    current = _current_jobs(request, session, printers)
    return [
        PrinterStatus(
            id=p.id,
            name=p.name,
            connection=connection(link_status(request, p.id)),
            online=is_online(p, now),
            last_report_at=p.last_report_at,
            current_job=current[p.id],
            slots=[slot_out(s) for s in p.slots],
        )
        for p in printers
    ]
