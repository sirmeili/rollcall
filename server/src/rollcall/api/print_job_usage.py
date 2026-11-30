"""What a print job used on one spool, as the Printer page shows it (#356): the figure that
counts and its source, with the AMS figure and the estimate side by side."""

from datetime import datetime

from pydantic import BaseModel, Field

from rollcall.db.print_job_models import PrintJobSlot
from rollcall.domain.enums import UsageSource
from rollcall.services import job_usage


class UsageOut(BaseModel):
    spool_id: int
    used_g: int | None = Field(description="The grams that count; null when unknown")
    source: UsageSource = Field(description="Where used_g came from")
    ams_g: int | None = Field(
        description="Measured by the AMS over the job, as measured: can be 0 or negative; "
        "null when the AMS doesn't measure the spool"
    )
    estimate_g: int | None = Field(
        description="The job's share of its request's holds on the spool's product; null "
        "when the job isn't linked"
    )
    corrected_by: str | None = Field(description="Who set the grams by hand, if anyone")
    corrected_at: datetime | None


def usage_out(slot: PrintJobSlot) -> UsageOut | None:
    """The slot's usage; None for a slot whose spool the AMS didn't know."""
    if slot.spool_id is None:
        return None
    found = job_usage.used_on(slot)
    return UsageOut(
        spool_id=slot.spool_id,
        used_g=found.grams,
        source=found.source,
        ams_g=slot.ams_g,
        estimate_g=slot.estimate_g,
        corrected_by=slot.admin_by.username if slot.admin_by is not None else None,
        corrected_at=slot.admin_at,
    )
