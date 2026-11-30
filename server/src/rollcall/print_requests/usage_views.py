"""What a request's print job used on each spool, as the request shows it (#356)."""

from dataclasses import dataclass
from datetime import datetime

from rollcall.db.print_job_models import PrintJob
from rollcall.domain.enums import UsageSource
from rollcall.services import job_usage


@dataclass(frozen=True)
class SpoolUsage:
    """The grams a print job used on one spool, where they came from, and the AMS figure
    and estimate side by side."""

    spool_id: int
    product_name: str
    color_rgba: str
    # None when unknown.
    used_g: int | None
    source: UsageSource
    # As measured, which can be 0 or negative; None when the AMS doesn't measure the spool.
    ams_g: int | None
    # None when the job isn't linked.
    estimate_g: int | None
    # Who set it by hand, and when.
    corrected_by: str | None
    corrected_at: datetime | None


def usage_of(job: PrintJob) -> list[SpoolUsage]:
    """Each spool the job used, by slot."""
    found = []
    for slot in job.slots:
        spool = slot.spool
        if spool is None:
            continue
        used = job_usage.used_on(slot)
        found.append(
            SpoolUsage(
                spool_id=spool.id,
                product_name=spool.product.display_name,
                color_rgba=spool.product.color_rgba,
                used_g=used.grams,
                source=used.source,
                ams_g=slot.ams_g,
                estimate_g=slot.estimate_g,
                corrected_by=slot.admin_by.username if slot.admin_by is not None else None,
                corrected_at=slot.admin_at,
            )
        )
    return found
