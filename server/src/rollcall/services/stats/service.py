"""Stats (#89): grams used, filament cost and spools emptied per day, week or month in `TZ`,
over a range, use by product and each person's use.

Grams used come reconciled from `grams_used.reconcile` (ADR-0029), worked out live.
"""

from collections import defaultdict
from dataclasses import dataclass, field
from datetime import date, datetime
from zoneinfo import ZoneInfo

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import SpoolState
from rollcall.services.filament_cost import SpoolUse, Tally
from rollcall.services.grams_used import GramsUsed, reconcile
from rollcall.services.job_requests import JobRequesters
from rollcall.services.stats.by_person import ByPerson, PersonUse
from rollcall.services.stats.by_product import ByProduct, UseByProduct
from rollcall.services.stats.open_durations import (
    OpenNow,
    ProductOpenDays,
    open_days_by_product,
    open_now,
)
from rollcall.services.stats.periods import (
    Grouping,
    local_day,
    period_start,
    period_starts,
    utc_bounds,
)


@dataclass
class Period:
    start: date
    grams_used: Tally = field(default_factory=Tally)
    spools_emptied: int = 0


@dataclass
class Stats:
    first: date
    last: date
    grouping: Grouping
    periods: list[Period]
    grams_used: Tally
    spools_emptied: int
    # Use by product, filament line and material (#382).
    by_product: UseByProduct = field(default_factory=UseByProduct)
    # Each person's use, Unassigned last (#383).
    by_person: list[PersonUse] = field(default_factory=list)
    # How long spools stay open (#384).
    open_durations: list[ProductOpenDays] = field(default_factory=list)
    open_now: list[OpenNow] = field(default_factory=list)


@dataclass(frozen=True)
class StatsRange:
    """The days stats cover, both included, in `zone`, grouped by `grouping`."""

    first: date
    last: date
    grouping: Grouping
    zone: ZoneInfo

    def holds(self, at: datetime) -> bool:
        return self.first <= local_day(at, self.zone) <= self.last

    def period_of(self, at: datetime) -> date:
        return period_start(local_day(at, self.zone), self.grouping)


def stats(session: Session, span: StatsRange, *, requesters: JobRequesters) -> Stats:
    """The stats over `span`; `requesters` says who requested the jobs linked to requests."""
    start, end = utc_bounds(span.first, span.last, span.zone)
    periods = {s: Period(s) for s in period_starts(span.first, span.last, span.grouping)}
    total = Tally()
    by_product = ByProduct(session)
    by_person = ByPerson(session, requesters)
    emptied = _emptied(session, start, end)
    used = reconcile(session, _used_spools(session, start, end) | {s.id for s in emptied})
    for use in _uses(session, used, span):
        for tally in (periods[span.period_of(use.at)].grams_used, total):
            tally.add_spool(use.used)
        by_product.add(use.used)
        by_person.add(use.job_id, use.person_id, use.used)
    counts: dict[date, int] = defaultdict(int)
    for spool in emptied:
        assert spool.emptied_at is not None  # noqa: S101 - selected for it
        counts[span.period_of(spool.emptied_at)] += 1
    for start_day, count in counts.items():
        periods[start_day].spools_emptied = count
    return Stats(
        span.first,
        span.last,
        span.grouping,
        list(periods.values()),
        total,
        sum(counts.values()),
        by_product=by_product.result(),
        by_person=by_person.result(),
        open_durations=open_days_by_product(emptied, span.zone),
        open_now=open_now(session, span.zone, datetime.now(span.zone).date()),
    )


@dataclass(frozen=True)
class _Use:
    """Grams used on a spool in the range: a job's, or Unassigned use on its Empty day."""

    used: SpoolUse
    at: datetime
    # The job's ID; None for Unassigned use from reconciliation.
    job_id: int | None = None
    # The person set on the job by hand, if any.
    person_id: int | None = None


def _uses(session: Session, used: GramsUsed, span: StatsRange) -> list[_Use]:
    """Every use in the range, with its spool (already loaded by `reconcile`)."""
    found = [
        _Use(
            SpoolUse(_spool(session, u.spool_id), u.grams, u.provisional),
            u.ended_at,
            u.job_id,
            u.person_id,
        )
        for u in used.jobs
    ]
    found += [
        _Use(SpoolUse(_spool(session, u.spool_id), u.grams, provisional=False), u.at)
        for u in used.unassigned
    ]
    return [use for use in found if span.holds(use.at)]


def _spool(session: Session, spool_id: int) -> Spool:
    spool = session.get(Spool, spool_id)
    assert spool is not None  # noqa: S101 - reconciled from it
    return spool


def _used_spools(session: Session, start: datetime, end: datetime) -> set[int]:
    """The spools of the jobs that ended in the range."""
    return {
        spool_id
        for spool_id in session.scalars(
            select(PrintJobSlot.spool_id)
            .join(PrintJobSlot.job)
            .where(PrintJob.ended_at >= start, PrintJob.ended_at < end)
            .distinct()
        )
        if spool_id is not None
    }


def _emptied(session: Session, start: datetime, end: datetime) -> list[Spool]:
    """The spools Empty now that went Empty in the range."""
    return list(
        session.scalars(
            select(Spool).where(
                Spool.state == SpoolState.EMPTY,
                Spool.emptied_at >= start,
                Spool.emptied_at < end,
            )
        )
    )
