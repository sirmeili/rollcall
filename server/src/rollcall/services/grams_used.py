"""Grams used, reconciled (ADR-0029): what each print job took from each spool.

A job's grams used on a spool start from its figure (`job_usage.used`: a hand correction,
else the estimate, else the AMS figure; unknown counts as 0 g). Only ended jobs count, failed
ones too. When the spool is Empty, its jobs are scaled to what it held when tracking began:

- its net weight, if it was known full: its first event a Received, or an Opened by a scan
  or by hand (Accept as new records a Received before the AMS's Opened);
- otherwise the AMS's first remaining % times its net weight: the start % of its earliest
  job that has one;
- otherwise nothing: its jobs' figures stand.

Hand-corrected figures stay fixed and the other jobs share the difference in proportion; when
the fixed figures reach the total, the others are 0 g. When the others add up to 0 g, they stay
so: the difference is Unassigned use, which only the stats show.

Nothing is stored: this works it out from jobs, spools and events each time, so undoing an
Empty undoes it. A figure on a spool not yet Empty is provisional. The stats are in the Rust
front door and work it out there (`server-rs/src/stats/grams_used.rs`); the figures must agree,
so a change here is made there too.
"""

from collections import defaultdict
from collections.abc import Collection
from dataclasses import dataclass

from sqlalchemy import select
from sqlalchemy.orm import Session, contains_eager, selectinload

from rollcall.db.models import Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import EventSource, EventType, SpoolState, UsageSource
from rollcall.domain.state import ACTION_TYPES
from rollcall.services import job_usage


@dataclass(frozen=True)
class JobUse:
    """One ended print job's grams used on one spool."""

    job_id: int
    spool_id: int
    grams: float
    # The spool isn't Empty yet, so the figure may still change.
    provisional: bool


def reconcile(session: Session, spool_ids: Collection[int]) -> list[JobUse]:
    """Grams used on each of the spools by every ended job."""
    if not spool_ids:
        return []
    spools = session.scalars(
        select(Spool).where(Spool.id.in_(spool_ids)).options(selectinload(Spool.events))
    ).all()
    slots: dict[int | None, list[PrintJobSlot]] = defaultdict(list)
    for slot in session.scalars(
        select(PrintJobSlot)
        .join(PrintJobSlot.job)
        .where(PrintJobSlot.spool_id.in_(spool_ids))
        .options(contains_eager(PrintJobSlot.job))
        .order_by(PrintJob.started_at, PrintJob.id)
    ):
        slots[slot.spool_id].append(slot)
    return [use for spool in spools for use in _reconcile_spool(spool, slots[spool.id])]


def _reconcile_spool(spool: Spool, slots: list[PrintJobSlot]) -> list[JobUse]:
    ended = [s for s in slots if s.job.ended_at is not None]
    figures = [float(job_usage.used_on(s).grams or 0) for s in ended]
    is_empty = spool.state is SpoolState.EMPTY and spool.emptied_at is not None
    target = _held_at_start(spool, slots) if is_empty else None
    if target is not None:
        fixed = [job_usage.used_on(s).source is UsageSource.ADMIN for s in ended]
        figures = _scaled(figures, fixed, target)
    return [
        JobUse(slot.job.id, spool.id, grams, provisional=not is_empty)
        for slot, grams in zip(ended, figures, strict=True)
    ]


def _scaled(figures: list[float], fixed: list[bool], target: float) -> list[float]:
    """The figures scaled so they add up to `target`, the fixed ones kept."""
    kept = sum(g for g, f in zip(figures, fixed, strict=True) if f)
    others = sum(g for g, f in zip(figures, fixed, strict=True) if not f)
    if others == 0:
        return figures
    factor = max(target - kept, 0.0) / others
    return [g if f else g * factor for g, f in zip(figures, fixed, strict=True)]


def _held_at_start(spool: Spool, slots: list[PrintJobSlot]) -> float | None:
    """What the spool held when tracking began, if anything says."""
    if spool.net_weight_g is None:
        return None
    if _known_full(spool):
        return float(spool.net_weight_g)
    first_pct = next((s.start_pct for s in slots if s.start_pct is not None), None)
    if first_pct is None:
        return None
    return first_pct * spool.net_weight_g / 100


def _known_full(spool: Spool) -> bool:
    """Its first event in effect is a Received, or an Opened by a scan or by hand."""
    actions = sorted(
        (e for e in spool.events if e.type in ACTION_TYPES and e.reverted_by is None),
        key=lambda e: (e.occurred_at, e.recorded_at),
    )
    if not actions:
        return False
    first = actions[0]
    if first.type is EventType.RECEIVED:
        return True
    return first.type is EventType.OPENED and first.source is not EventSource.AMS
