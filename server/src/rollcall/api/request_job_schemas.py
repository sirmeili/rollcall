"""A request's print jobs, as the request routes show them (#353, #355, #356)."""

from datetime import datetime

from pydantic import BaseModel

from rollcall.api.cost_schemas import FilamentCostOut
from rollcall.domain.enums import PrintJobResult, UsageSource


class ProgressOut(BaseModel):
    """The current attempt's print jobs: "finished of job_count printed, failed failed"."""

    finished: int
    failed: int
    job_count: int


class SpoolUsageOut(BaseModel):
    """What a print job used on one spool: the grams that count and their source, with the
    AMS figure and the estimate side by side."""

    spool_id: int
    product_name: str
    color_rgba: str
    # The grams that count; null when unknown.
    used_g: int | None
    # ams, estimate, unknown or admin.
    source: UsageSource
    # Measured by the AMS, as measured: can be 0 or negative; null when it doesn't measure
    # the spool.
    ams_g: int | None
    # The job's share of the request's holds on the spool's product.
    estimate_g: int | None
    # Who set the grams by hand, and when.
    corrected_by: str | None
    corrected_at: datetime | None


class RequestJobOut(BaseModel):
    id: int
    name: str | None
    # The printer's name as it was when the job ran.
    printer_name: str
    started_at: datetime
    ended_at: datetime | None
    # finished, failed or end_not_seen; null while it runs.
    result: PrintJobResult | None
    # Whether a person corrected its result.
    result_corrected: bool
    # What it used on each spool (#356), by slot; null for a caller who doesn't run printing.
    usage: list[SpoolUsageOut] | None
    # Its grams used priced as Stats prices them; null while it runs.
    filament_cost: FilamentCostOut | None


class AttemptJobsOut(BaseModel):
    attempt: int
    # Newest first.
    jobs: list[RequestJobOut]


class MarkOut(BaseModel):
    printer_id: int
    printer_name: str
