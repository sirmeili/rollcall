"""Printer status (#345) for the MCP endpoint's `printer_status` tool: each printer with its AMS
slots, for Editors and Admins.

The printer link, and so what each printer does now, is the Rust front door's
(`server-rs/src/printer/`), which also answers `GET /api/v1/printers/status`. This process has
no link, so here each printer's connection is `not_configured` and it has no current job, until
the MCP endpoint moves (#460).
"""

from datetime import datetime, timedelta
from enum import StrEnum

from pydantic import BaseModel, Field
from sqlalchemy import select
from sqlalchemy.orm import Session, selectinload

from rollcall.api.read_schemas import ProductDetail
from rollcall.api.views import product_detail
from rollcall.db.models import Printer, PrinterSlot, Spool
from rollcall.db.types import utcnow
from rollcall.domain.enums import JobState, RequestStatus
from rollcall.services.queries import UNKNOWN

# A printer reports at least every few minutes while connected (pushall every 30 min,
# and changes as they happen); one silent for 5 minutes counts as offline.
ONLINE_WINDOW = timedelta(minutes=5)


class Connection(StrEnum):
    """A printer's link as the API gives it: its link state, or not configured."""

    STARTING = "starting"
    CONNECTED = "connected"
    DISCONNECTED = "disconnected"
    PIN_MISMATCH = "pin_mismatch"
    # Without a usable access code, the printer has no link.
    NOT_CONFIGURED = "not_configured"


class SlotSpool(BaseModel):
    id: int
    state: str
    product: ProductDetail


class SlotOut(BaseModel):
    ams_index: int = Field(description="0-3: AMS 1 to 4; 128 and up: AMS HT 1, 2...")
    tray_index: int = Field(description="0-based; shown as slot 1 to 4")
    filament_type: str | None
    color_rgba: str | None
    remaining_pct: int | None
    spool: SlotSpool | None = Field(description="Null for an empty slot or a spool without a tag")
    updated_at: datetime


class ProgressOut(BaseModel):
    finished: int
    failed: int
    job_count: int


class JobRequestOut(BaseModel):
    id: int
    title: str
    status: RequestStatus
    progress: ProgressOut | None = Field(
        description="The current attempt's print jobs, while it has one"
    )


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


def _slot_out(slot: PrinterSlot) -> SlotOut:
    spool: Spool | None = slot.spool
    return SlotOut(
        ams_index=slot.ams_index,
        tray_index=slot.tray_index,
        filament_type=slot.filament_type,
        color_rgba=slot.color_rgba,
        remaining_pct=slot.remaining_pct,
        spool=SlotSpool(
            id=spool.id,
            state=spool.state.value if spool.state else UNKNOWN,
            product=product_detail(spool.product),
        )
        if spool
        else None,
        updated_at=slot.updated_at,
    )


def _is_online(printer: Printer, now: datetime) -> bool:
    return printer.last_report_at is not None and now - printer.last_report_at <= ONLINE_WINDOW


def printer_status(session: Session) -> list[PrinterStatus]:
    """Each printer, by name, with its AMS slots and the spool loaded in each."""
    now = utcnow()
    query = (
        select(Printer)
        .options(
            selectinload(Printer.slots).selectinload(PrinterSlot.spool).selectinload(Spool.product)
        )
        .order_by(Printer.name, Printer.id)
    )
    return [
        PrinterStatus(
            id=p.id,
            name=p.name,
            connection=Connection.NOT_CONFIGURED,
            online=_is_online(p, now),
            last_report_at=p.last_report_at,
            current_job=None,
            slots=[_slot_out(s) for s in p.slots],
        )
        for p in session.scalars(query)
    ]
