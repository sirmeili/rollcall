"""What each print job used on each spool (#356): a record on the job, not events (ADR-0019).

Each slot a job used keeps, for the spool loaded there, every figure there is:

- **AMS**: the spool's remaining % when the job first used the slot, minus at the job's
  end, times its net weight, exactly as measured. The AMS reports whole percent and its
  figure jumps about, so this can be 0 or negative. Kept only when the AMS reported a
  remaining % for the spool at both ends: such a spool is one the AMS measures.
- **Estimate**: for a job linked to a request, its share of the request's holds on the
  spool's product.
- **Admin**: a figure an Editor or Admin set by hand, kept with who and when. The Rust front
  door sets it (`server-rs/src/print_jobs/used.rs`).

`used` picks the figure that counts. A job lowers grams left only on a spool the AMS doesn't
measure, by the figure used, never below 0, and a later figure adjusts it by the difference
(`apply`). The printer link works the figures out: the Rust front door's
(`server-rs/src/printer/jobs.rs`).

Callers own the transaction: this flushes but does not commit.
"""

from dataclasses import dataclass

from sqlalchemy.orm import Session

from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import UsageSource
from rollcall.services import stock_changes


@dataclass(frozen=True)
class Used:
    """The grams that count for a job on one spool, and where they came from."""

    grams: int | None
    source: UsageSource


def used(ams_g: int | None, estimate_g: int | None, admin_g: int | None) -> Used:
    """The figure that counts, from the figures a job has on a spool.

    The rule: a hand figure replaces everything. Otherwise the estimate counts whenever
    there is one (the job is linked), because the AMS's remaining % proved too jumpy to
    trust over a small print. An unlinked job falls back to the AMS figure, a negative one
    counting as 0 g. With neither, the grams are unknown.
    """
    if admin_g is not None:
        return Used(admin_g, UsageSource.ADMIN)
    if estimate_g is not None:
        return Used(estimate_g, UsageSource.ESTIMATE)
    if ams_g is not None:
        return Used(max(ams_g, 0), UsageSource.AMS)
    return Used(None, UsageSource.UNKNOWN)


def used_on(slot: PrintJobSlot) -> Used:
    return used(slot.ams_g, slot.estimate_g, slot.admin_g)


def measured(slot: PrintJobSlot) -> bool:
    """Whether the AMS measures the slot's spool: it reported a remaining % at both ends."""
    return slot.ams_g is not None


def apply(session: Session, job: PrintJob) -> None:
    """Bring grams left up to date with what the ended job used, on each spool the AMS
    doesn't measure: by the difference from what it already took, never below 0 nor above
    the net weight."""
    if job.ended_at is None:
        return
    for slot in job.slots:
        spool = slot.spool
        if spool is None or measured(slot):
            continue
        target = used_on(slot).grams or 0
        difference = target - slot.applied_g
        if difference == 0:
            continue
        slot.applied_g = target
        if spool.grams_left_g is None:
            continue
        left = max(spool.grams_left_g - difference, 0)
        if spool.net_weight_g is not None:
            left = min(left, spool.net_weight_g)
        if left != spool.grams_left_g:
            spool.grams_left_g = left
            stock_changes.changed(session)
    session.flush()
