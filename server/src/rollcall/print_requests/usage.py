"""The estimate of what a print job linked to a request used on each spool (#356).

For each spool the job used, the estimate is the job's share of the request's holds on that
spool's product (each hold's share, `shares`), whichever roll of the product was held: split
evenly when the job used several spools of the product, and for a failed job, or one whose
end wasn't seen, scaled by the progress it reached. A spool of a product the request holds
none of has no estimate, nor does a failed job whose progress RollCall didn't see.

Inventory keeps the figures and picks the one used (`services/job_usage`). This only works
the estimate out from the job's current link, so whatever links, unlinks or corrects a job
calls `estimate` again; an unlinked job's estimates are cleared.
"""

from collections import defaultdict

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.db.request_models import RequestPrintJob
from rollcall.domain.enums import PrintJobResult
from rollcall.print_requests import shares
from rollcall.services import job_usage


def _scale(job: PrintJob) -> float | None:
    if job.result is PrintJobResult.FINISHED:
        return 1.0
    if job.progress_pct is None:
        return None
    return job.progress_pct / 100


def _jobs_left(link: RequestPrintJob) -> int:
    """The jobs still to print in the link's attempt, counting this one."""
    others = sum(
        1
        for other in link.request.print_jobs
        if other.attempt == link.attempt
        and other.id != link.id
        and other.job.result is PrintJobResult.FINISHED
    )
    return link.request.job_count - others


def estimate(session: Session, job: PrintJob) -> None:
    """Set the ended job's estimate on each spool it used, from the request it is linked to
    now; clear them when it is linked to none."""
    if job.ended_at is None:
        return
    link = session.scalar(select(RequestPrintJob).where(RequestPrintJob.print_job_id == job.id))
    scale = _scale(job) if link is not None else None
    if link is None or scale is None:
        job_usage.set_estimates(session, job, {})
        return
    held = shares.by_product(session, link.request, _jobs_left(link))
    used: dict[int, list[PrintJobSlot]] = defaultdict(list)
    for slot in job.slots:
        if slot.spool is not None and slot.spool.product_id in held:
            used[slot.spool.product_id].append(slot)
    estimates = {
        slot.id: round(held[product_id] * scale / len(slots))
        for product_id, slots in used.items()
        for slot in slots
    }
    job_usage.set_estimates(session, job, estimates)
