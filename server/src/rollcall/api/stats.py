"""Stats (#89): read-only, for every role, machine tokens included."""

from datetime import date, datetime
from typing import Annotated, Any
from zoneinfo import ZoneInfo

from fastapi import APIRouter, Query, Request
from fastapi.exceptions import RequestValidationError
from pydantic import BaseModel, ConfigDict, Field

from rollcall.app_settings.store import SettingsStore
from rollcall.auth import DbSession, Viewer
from rollcall.db.models import Product
from rollcall.services.stats.periods import Grouping, months_before
from rollcall.services.stats.service import Stats, StatsRange, Tally, stats

router = APIRouter(tags=["stats"])

# A range longer than this is refused, so a day grouping stays a few thousand periods.
MAX_DAYS = 3660


class GramsOut(BaseModel):
    grams: int = Field(description="Grams used, to the nearest gram")
    provisional: bool = Field(
        description='Some of it is on a spool not yet Empty, so it may change: shown as "about"'
    )


class PeriodOut(BaseModel):
    start: date = Field(description="The period's first day, in TZ; weeks start on Monday")
    grams_used: GramsOut
    spools_emptied: int


# --- How long spools stay open (#384) ---------------------------------------------------------


class StatsProductOut(BaseModel):
    id: int
    display_name: str
    color_rgba: str


class OpenDurationOut(BaseModel):
    product: StatsProductOut
    median_days: float = Field(
        description="Median days from Opened to Empty, in TZ, over its spools emptied in the range"
    )
    spools: int = Field(description="How many spools the median is based on")


class OpenNowOut(BaseModel):
    spool_id: int
    product: StatsProductOut
    location: str | None
    opened_at: datetime
    days_open: int = Field(description="Days since it was Opened, in TZ")


def _product(product: Product) -> StatsProductOut:
    return StatsProductOut(
        id=product.id, display_name=product.display_name, color_rgba=product.color_rgba
    )


def _open_durations(found: Stats) -> list[OpenDurationOut]:
    return [
        OpenDurationOut(product=_product(d.product), median_days=d.median_days, spools=d.spools)
        for d in found.open_durations
    ]


def _open_now(found: Stats) -> list[OpenNowOut]:
    return [
        OpenNowOut(
            spool_id=o.spool.id,
            product=_product(o.spool.product),
            location=o.spool.location,
            opened_at=o.opened_at,
            days_open=o.days_open,
        )
        for o in found.open_now
    ]


# --- The whole response -----------------------------------------------------------------------


class StatsOut(BaseModel):
    model_config = ConfigDict(populate_by_name=True)

    first: date = Field(serialization_alias="from")
    to: date
    group: Grouping
    grams_used: GramsOut = Field(description="Over the whole range")
    spools_emptied: int = Field(description="Over the whole range")
    periods: list[PeriodOut] = Field(description="Every period in the range, oldest first")
    open_durations: list[OpenDurationOut] = Field(
        description="Per product with spools emptied in the range, by product name"
    )
    open_now: list[OpenNowOut] = Field(
        description="The spools Open now, whatever the range, oldest first"
    )


def _grams(tally: Tally) -> GramsOut:
    return GramsOut(grams=round(tally.grams), provisional=tally.provisional)


def _out(found: Stats) -> StatsOut:
    return StatsOut(
        first=found.first,
        to=found.last,
        group=found.grouping,
        grams_used=_grams(found.grams_used),
        spools_emptied=found.spools_emptied,
        periods=[
            PeriodOut(
                start=p.start, grams_used=_grams(p.grams_used), spools_emptied=p.spools_emptied
            )
            for p in found.periods
        ],
        open_durations=_open_durations(found),
        open_now=_open_now(found),
    )


def _refuse(field: str, message: str) -> RequestValidationError:
    error: dict[str, Any] = {"type": "value_error", "loc": ("query", field), "msg": message}
    return RequestValidationError([error])


@router.get("/stats", response_model=StatsOut, response_model_by_alias=True)
def get_stats(
    _: Viewer,
    session: DbSession,
    request: Request,
    first: Annotated[date | None, Query(alias="from", description="First day, in TZ")] = None,
    to: Annotated[date | None, Query(description="Last day, in TZ; defaults to today")] = None,
    group: Grouping = Grouping.MONTH,
) -> StatsOut:
    """Grams used and spools emptied per day, week or month in TZ, from `from` to `to`, both
    included. The range defaults to the 12 months up to today, this month included.
    Also how long spools stay open: each product's median days from Opened to Empty over its
    spools emptied in the range, and the spools Open now."""
    store: SettingsStore = request.app.state.settings_store
    zone = ZoneInfo(store.time_zone())
    last = to or datetime.now(zone).date()
    first = first or months_before(last, 11)
    if first > last:
        raise _refuse("from", "The first day must not be after the last.")
    if (last - first).days > MAX_DAYS:
        raise _refuse("from", "The range can be at most 10 years.")
    return _out(stats(session, StatsRange(first, last, group, zone)))
