"""The Printer page's data (#352), for Editors and Admins: each printer's current job, live
from its link, with the request it belongs to, each printer's Next to print request (#353),
and the recent print jobs, each with the request it belongs to (#355). Printer status
(#345) gives each printer's current job beside its AMS slots, for scripts and MCP. A Viewer
reads none of them (ADR-0017). The requests are read through the `JobRequestReader` wired
in at start (ADR-0020).

An Editor or Admin sets or clears the person on a job linked to no request (#378). A
change records who made it, so tokens are refused. It answers 404 for a job that isn't
there, 409 for a job linked to a request (always its requester's: see Unassigned in
GLOSSARY.md, and ADR-0029) or put in a collection (its owner's, #419), and 422 for a user
who isn't there or is disabled.
"""

from datetime import datetime
from typing import Annotated

from fastapi import APIRouter, HTTPException, Query, Request, status
from pydantic import BaseModel, Field
from sqlalchemy import select
from sqlalchemy.orm import Session, selectinload

from rollcall.api.print_job_requests import JobRequestOut, job_request_out
from rollcall.api.print_job_usage import UsageOut, usage_out
from rollcall.api.printers import (
    Connection,
    SlotOut,
    connection,
    is_online,
    link_status,
    slot_out,
)
from rollcall.api.schemas import Strict
from rollcall.auth import DbSession, Editor, SignedInEditor, problems
from rollcall.db.models import Printer, PrinterSlot, Spool, User
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.db.types import utcnow
from rollcall.domain.enums import JobState, PrintJobResult
from rollcall.printer.job_report import AmsSlot, JobReport
from rollcall.services.job_requests import JobCollection, JobRequest, JobRequestReader
from rollcall.services.print_jobs import RECENT_LIMIT, recent_jobs, recorded_job, set_person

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


class JobSlotOut(AmsSlotOut):
    spool_id: int | None = Field(description="The spool loaded there while the job ran")
    product_name: str | None
    color_rgba: str | None
    usage: UsageOut | None = Field(description="What the job used on that spool (#356)")


class JobPersonOut(BaseModel):
    user_id: int
    username: str
    set_by: str | None = Field(description="Who set it; null once that account is gone")
    set_at: datetime


class PersonChoice(BaseModel):
    id: int
    username: str


class JobPersonIn(Strict):
    user_id: int | None = Field(description="The person; null clears it")


class JobCollectionOut(BaseModel):
    id: int
    name: str
    owner: str | None = Field(
        description="The owner's username, whose use the job is; null once their account is deleted"
    )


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
    person: JobPersonOut | None = Field(
        description="Whose use a job linked to no request is, set by hand; null when "
        "Unassigned. A job linked to a request is its requester's, and has none"
    )
    collection: JobCollectionOut | None = Field(
        default=None,
        description="The collection it was put in directly (#419), whose owner's use it is; "
        "it then has no person. Null for every token, which reads no collection",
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


def _collection_out(found: JobCollection | None) -> JobCollectionOut | None:
    if found is None:
        return None
    return JobCollectionOut(id=found.id, name=found.name, owner=found.owner)


def _job(
    job: PrintJob, request: JobRequestOut | None, collection: JobCollection | None = None
) -> PrintJobOut:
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
        person=_person(job),
        collection=_collection_out(collection),
    )


def _person(job: PrintJob) -> JobPersonOut | None:
    if job.person is None or job.person_at is None:
        return None
    return JobPersonOut(
        user_id=job.person.id,
        username=job.person.username,
        set_by=job.person_by.username if job.person_by is not None else None,
        set_at=job.person_at,
    )


@router.get("/print-jobs", response_model=list[PrintJobOut])
def list_print_jobs(
    request: Request,
    caller: Editor,
    session: DbSession,
    printer_id: int | None = None,
    limit: Annotated[int, Query(ge=1, le=MAX_LIMIT)] = RECENT_LIMIT,
) -> list[PrintJobOut]:
    """Print jobs, newest first: every printer's, or one printer's, each with the request
    it belongs to, and to a person the collection it was put in. Collections are for people
    (#414): tokens read none."""
    jobs = recent_jobs(session, printer_id=printer_id, limit=limit)
    reader = _job_requests(request)
    linked = reader.linked(session, [j.id for j in jobs])
    collected = reader.collected(session, [j.id for j in jobs]) if caller.user else {}
    return [_job(j, job_request_out(linked.get(j.id)), collected.get(j.id)) for j in jobs]


@router.get("/print-jobs/people", response_model=list[PersonChoice])
def people(_: Editor, session: DbSession) -> list[PersonChoice]:
    """Who a print job's person can be: every account that isn't disabled, by username."""
    users = session.scalars(select(User).where(User.disabled_at.is_(None)).order_by(User.username))
    return [PersonChoice(id=u.id, username=u.username) for u in users]


@router.put("/print-jobs/{job_id}/person", response_model=PrintJobOut)
def set_job_person(
    job_id: int,
    body: JobPersonIn,
    request: Request,
    caller: SignedInEditor,
    session: DbSession,
) -> PrintJobOut:
    """Set the person on a print job linked to no request, or clear it, recording who did
    and when."""
    job = session.get(PrintJob, job_id)
    if job is None:
        raise HTTPException(status.HTTP_404_NOT_FOUND, "no such print job")
    if _job_requests(request).linked(session, [job.id]):
        raise HTTPException(
            status.HTTP_409_CONFLICT,
            "the print job is linked to a print request, so it is its requester's",
        )
    if _job_requests(request).collected(session, [job.id]):
        raise HTTPException(
            status.HTTP_409_CONFLICT,
            "the print job is in a collection, so it is the collection owner's",
        )
    person = None
    if body.user_id is not None:
        person = session.get(User, body.user_id)
        if person is None or person.disabled_at is not None:
            raise problems({"user_id": "Choose an account that isn't disabled."})
    assert caller.user is not None  # noqa: S101 - SignedInEditor admits signed-in users only
    set_person(job, person, caller.user, utcnow())
    session.commit()
    return _job(job, None)
