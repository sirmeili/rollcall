"""What each print job used on each spool (#356): a record on the job, not events (ADR-0019).

Each slot a job used keeps, for the spool loaded there, every figure there is:

- **AMS**: the spool's remaining % when the job first used the slot, minus at the job's
  end, times its net weight, exactly as measured. The AMS reports whole percent and its
  figure jumps about, so this can be 0 or negative. Kept only when the AMS reported a
  remaining % for the spool at both ends: such a spool is one the AMS measures.
- **Estimate**: for a job linked to a request, its share of the request's holds on the
  spool's product. Print Requests works it out and sets it (`set_estimates`), since
  Inventory never reads requests (ADR-0014).
- **Admin**: a figure an Editor or Admin set by hand, kept with who and when.

`used` picks the figure that counts. Grams left still come from the AMS for a spool it
measures; a job lowers grams left only on a spool the AMS doesn't measure, by the figure
used, never below 0, and a later figure adjusts it by the difference. No `used` events are
recorded (ADR-0001).

Callers own the transaction: this flushes but does not commit.
"""

from dataclasses import dataclass
from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.db.models import Printer, User
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import UsageSource
from rollcall.services import stock_changes

MAX_GRAMS = 10_000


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


def _loaded_pct(printer: Printer, slot: PrintJobSlot) -> int | None:
    """The AMS's remaining % now for the slot's spool, if it is still loaded there."""
    where = (slot.ams_index, slot.tray_index)
    loaded = next((s for s in printer.slots if (s.ams_index, s.tray_index) == where), None)
    if loaded is None or loaded.spool_id is None or loaded.spool_id != slot.spool_id:
        return None
    return loaded.remaining_pct


def start(printer: Printer, slot: PrintJobSlot) -> None:
    """The job has started using the slot: keep the AMS's remaining % for its spool."""
    slot.start_pct = _loaded_pct(printer, slot)


def measure(session: Session, job: PrintJob, printer: Printer | None) -> None:
    """The job has ended: work out the AMS figure for each spool, and lower grams left by
    what each spool the AMS doesn't measure used."""
    for slot in job.slots:
        end = _loaded_pct(printer, slot) if printer is not None else None
        net = slot.spool.net_weight_g if slot.spool is not None else None
        if slot.start_pct is not None and end is not None and net is not None:
            slot.ams_g = round((slot.start_pct - end) * net / 100)
    apply(session, job)


def set_estimates(session: Session, job: PrintJob, estimates: dict[int, int]) -> None:
    """Set the job's estimate on each slot, by slot ID; a slot left out has none (an
    unlinked job). Grams left follow on spools the AMS doesn't measure."""
    for slot in job.slots:
        slot.estimate_g = estimates.get(slot.id)
    apply(session, job)


def correct(session: Session, slot: PrintJobSlot, grams: int, user: User, now: datetime) -> None:
    """An Editor's or Admin's figure for the slot's spool, replacing the others."""
    slot.admin_g = grams
    slot.admin_by = user
    slot.admin_at = now
    apply(session, slot.job)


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
