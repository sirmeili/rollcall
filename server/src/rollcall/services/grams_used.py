"""Grams used, reconciled (ADR-0029): what each print job took from each spool, and what an
Empty spool lost that no job accounts for (Unassigned use).

A job's grams used on a spool start from its figure (`job_usage.used`: a hand correction,
else the estimate, else the AMS figure; unknown counts as 0 g). Only ended jobs count, failed
ones too. When the spool is Empty, its jobs are scaled to what it held when tracking began:

- its net weight, if it was known full: its first event a Received, or an Opened by a scan
  or by hand (Accept as new records a Received before the AMS's Opened);
- otherwise the AMS's first remaining % times its net weight: the start % of its earliest
  job that has one;
- otherwise nothing: its jobs' figures stand.

Hand-corrected figures stay fixed and the other jobs share the difference in proportion; when
the fixed figures reach the total, the others are 0 g. When the others add up to 0 g (or the
spool has no jobs), the difference is Unassigned use on the day the spool went Empty.

Nothing is stored: this works it out from jobs, spools and events each time, so undoing an
Empty undoes it. A figure on a spool not yet Empty is provisional. Stats, filament cost and
each person's use all read grams used from here, so the figures agree everywhere.
"""

from collections import defaultdict
from collections.abc import Collection
from dataclasses import dataclass
from datetime import datetime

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
    ended_at: datetime
    grams: float
    # The spool isn't Empty yet, so the figure may still change.
    provisional: bool
    # The person set on the job by hand, if any (a linked job is its requester's instead).
    person_id: int | None = None


@dataclass(frozen=True)
class UnassignedUse:
    """What an Empty spool held that none of its jobs account for, on the day it emptied."""

    spool_id: int
    at: datetime
    grams: float


@dataclass(frozen=True)
class GramsUsed:
    jobs: list[JobUse]
    unassigned: list[UnassignedUse]


def reconcile(session: Session, spool_ids: Collection[int]) -> GramsUsed:
    """Grams used on each of the spools: every ended job's, and any Unassigned use."""
    if not spool_ids:
        return GramsUsed([], [])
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
    found = GramsUsed([], [])
    for spool in spools:
        _reconcile_spool(spool, slots[spool.id], found)
    return found


def _reconcile_spool(spool: Spool, slots: list[PrintJobSlot], found: GramsUsed) -> None:
    ended = [s for s in slots if s.job.ended_at is not None]
    figures = [float(job_usage.used_on(s).grams or 0) for s in ended]
    is_empty = spool.state is SpoolState.EMPTY and spool.emptied_at is not None
    target = _held_at_start(spool, slots) if is_empty else None
    if target is not None:
        assert spool.emptied_at is not None  # noqa: S101 - checked with is_empty
        fixed = [job_usage.used_on(s).source is UsageSource.ADMIN for s in ended]
        figures, left_over = _scaled(figures, fixed, target)
        if left_over > 0:
            found.unassigned.append(UnassignedUse(spool.id, spool.emptied_at, left_over))
    for slot, grams in zip(ended, figures, strict=True):
        assert slot.job.ended_at is not None  # noqa: S101 - only ended jobs
        found.jobs.append(
            JobUse(
                slot.job.id,
                spool.id,
                slot.job.ended_at,
                grams,
                provisional=not is_empty,
                person_id=slot.job.person_id,
            )
        )


def _scaled(figures: list[float], fixed: list[bool], target: float) -> tuple[list[float], float]:
    """The figures scaled so they add up to `target`, the fixed ones kept; and what is left
    over when the others used nothing."""
    kept = sum(g for g, f in zip(figures, fixed, strict=True) if f)
    others = sum(g for g, f in zip(figures, fixed, strict=True) if not f)
    share = max(target - kept, 0.0)
    if others == 0:
        return figures, share
    factor = share / others
    return [g if f else g * factor for g, f in zip(figures, fixed, strict=True)], 0.0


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
