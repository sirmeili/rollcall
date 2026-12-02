"""Stats (#89): grams used and spools emptied per day, week or month in `TZ`, over a range.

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
from rollcall.services.grams_used import reconcile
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
class Tally:
    """Grams used added up, and whether any of it is provisional (shown as "about")."""

    grams: float = 0.0
    provisional: bool = False

    def add(self, grams: float, *, provisional: bool) -> None:
        self.grams += grams
        self.provisional = self.provisional or provisional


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


def stats(session: Session, span: StatsRange) -> Stats:
    start, end = utc_bounds(span.first, span.last, span.zone)
    periods = {s: Period(s) for s in period_starts(span.first, span.last, span.grouping)}
    total = Tally()
    emptied = _emptied(session, start, end)
    used = reconcile(session, _used_spools(session, start, end) | {s.id for s in emptied})
    for use in used.jobs:
        if span.holds(use.ended_at):
            periods[span.period_of(use.ended_at)].grams_used.add(
                use.grams, provisional=use.provisional
            )
            total.add(use.grams, provisional=use.provisional)
    for left in used.unassigned:
        if span.holds(left.at):
            periods[span.period_of(left.at)].grams_used.add(left.grams, provisional=False)
            total.add(left.grams, provisional=False)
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
        open_durations=open_days_by_product(emptied, span.zone),
        open_now=open_now(session, span.zone, datetime.now(span.zone).date()),
    )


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
