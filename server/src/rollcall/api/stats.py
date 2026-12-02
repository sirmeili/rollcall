"""Stats (#89): read-only, for every role, machine tokens included."""

from datetime import date, datetime
from typing import Annotated, Any
from zoneinfo import ZoneInfo

from fastapi import APIRouter, Query, Request
from fastapi.exceptions import RequestValidationError
from pydantic import BaseModel, ConfigDict, Field

from rollcall.app_settings.store import SettingsStore
from rollcall.auth import DbSession, Viewer
from rollcall.services.stats.periods import Grouping, months_before
from rollcall.services.filament_cost import Tally
from rollcall.services.stats.service import Stats, StatsRange, stats

router = APIRouter(tags=["stats"])

# A range longer than this is refused, so a day grouping stays a few thousand periods.
MAX_DAYS = 3660


class GramsOut(BaseModel):
    grams: int = Field(description="Grams used, to the nearest gram")
    provisional: bool = Field(
        description='Some of it is on a spool not yet Empty, so it may change: shown as "about"'
    )


class FilamentCostOut(BaseModel):
    known_minor: int = Field(
        description="The cost of the grams on priced spools, in minor units of the currency"
    )
    unpriced_grams: int = Field(
        description="Grams on spools with no price or no net weight: not counted as free"
    )
    provisional: bool = Field(
        description='Some of it is on a spool not yet Empty, so it may change: shown as "about"'
    )


class PeriodOut(BaseModel):
    start: date = Field(description="The period's first day, in TZ; weeks start on Monday")
    grams_used: GramsOut
    filament_cost: FilamentCostOut
    spools_emptied: int


class StatsOut(BaseModel):
    model_config = ConfigDict(populate_by_name=True)

    first: date = Field(serialization_alias="from")
    to: date
    group: Grouping
    grams_used: GramsOut = Field(description="Over the whole range")
    filament_cost: FilamentCostOut = Field(description="Over the whole range")
    spools_emptied: int = Field(description="Over the whole range")
    periods: list[PeriodOut] = Field(description="Every period in the range, oldest first")


def _grams(tally: Tally) -> GramsOut:
    return GramsOut(grams=round(tally.grams), provisional=tally.provisional)


def _cost(tally: Tally) -> FilamentCostOut:
    return FilamentCostOut(
        known_minor=round(tally.known_minor),
        unpriced_grams=round(tally.unpriced_grams),
        provisional=tally.provisional,
    )


def _out(found: Stats) -> StatsOut:
    return StatsOut(
        first=found.first,
        to=found.last,
        group=found.grouping,
        grams_used=_grams(found.grams_used),
        filament_cost=_cost(found.grams_used),
        spools_emptied=found.spools_emptied,
        periods=[
            PeriodOut(
                start=p.start,
                grams_used=_grams(p.grams_used),
                filament_cost=_cost(p.grams_used),
                spools_emptied=p.spools_emptied,
            )
            for p in found.periods
        ],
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
    included. The range defaults to the 12 months up to today, this month included."""
    store: SettingsStore = request.app.state.settings_store
    zone = ZoneInfo(store.time_zone())
    last = to or datetime.now(zone).date()
    first = first or months_before(last, 11)
    if first > last:
        raise _refuse("from", "The first day must not be after the last.")
    if (last - first).days > MAX_DAYS:
        raise _refuse("from", "The range can be at most 10 years.")
    return _out(stats(session, StatsRange(first, last, group, zone)))
