"""The periods stats are grouped by: days, weeks starting on Monday, or months, in the
server's time zone (`TZ`)."""

from datetime import UTC, date, datetime, time, timedelta
from enum import StrEnum
from zoneinfo import ZoneInfo


class Grouping(StrEnum):
    DAY = "day"
    WEEK = "week"
    MONTH = "month"


def period_start(day: date, grouping: Grouping) -> date:
    """The first day of the period `day` falls in."""
    if grouping is Grouping.WEEK:
        return day - timedelta(days=day.weekday())
    if grouping is Grouping.MONTH:
        return day.replace(day=1)
    return day


def _next(start: date, grouping: Grouping) -> date:
    if grouping is Grouping.WEEK:
        return start + timedelta(days=7)
    if grouping is Grouping.MONTH:
        return (start.replace(day=28) + timedelta(days=4)).replace(day=1)
    return start + timedelta(days=1)


def period_starts(first: date, last: date, grouping: Grouping) -> list[date]:
    """The start of every period from the one holding `first` to the one holding `last`."""
    starts = [period_start(first, grouping)]
    while (following := _next(starts[-1], grouping)) <= last:
        starts.append(following)
    return starts


def months_before(day: date, months: int) -> date:
    """The first of the month `months` before `day`'s."""
    index = day.year * 12 + day.month - 1 - months
    return date(index // 12, index % 12 + 1, 1)


def local_day(at: datetime, zone: ZoneInfo) -> date:
    return at.astimezone(zone).date()


def utc_bounds(first: date, last: date, zone: ZoneInfo) -> tuple[datetime, datetime]:
    """From the start of `first` to the start of the day after `last`, in `zone`, as UTC."""
    start = datetime.combine(first, time(), tzinfo=zone)
    end = datetime.combine(last + timedelta(days=1), time(), tzinfo=zone)
    return start.astimezone(UTC), end.astimezone(UTC)
