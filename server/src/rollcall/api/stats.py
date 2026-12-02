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
from rollcall.services.filament_cost import Tally
from rollcall.services.job_requests import JobRequesters
from rollcall.services.stats.by_person import PersonUse
from rollcall.services.stats.by_product import GroupUse, UseByProduct
from rollcall.services.stats.periods import Grouping, months_before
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


class StatsProductOut(BaseModel):
    id: int
    display_name: str
    color_rgba: str


def _product(product: Product) -> StatsProductOut:
    return StatsProductOut(
        id=product.id, display_name=product.display_name, color_rgba=product.color_rgba
    )


# --- Use by product, filament line and material (#382) -----------------------------------------


class ProductUseOut(BaseModel):
    product: StatsProductOut
    grams_used: GramsOut
    filament_cost: FilamentCostOut


class GroupUseOut(BaseModel):
    name: str = Field(
        description='The filament line, such as "PLA Basic"; or the material, such as "PLA"'
    )
    grams_used: GramsOut
    filament_cost: FilamentCostOut


def _by_product(found: UseByProduct) -> list[ProductUseOut]:
    return [
        ProductUseOut(
            product=_product(p.product),
            grams_used=_grams(p.used),
            filament_cost=_cost(p.used),
        )
        for p in found.products
    ]


def _by_group(found: list[GroupUse]) -> list[GroupUseOut]:
    return [
        GroupUseOut(name=g.name, grams_used=_grams(g.used), filament_cost=_cost(g.used))
        for g in found
    ]


# --- Each person's use (#383) -----------------------------------------------------------------


class UsePersonOut(BaseModel):
    id: int
    username: str


class PersonUseOut(BaseModel):
    person: UsePersonOut | None = Field(description="None: Unassigned")
    grams_used: GramsOut
    filament_cost: FilamentCostOut


def _by_person(found: list[PersonUse]) -> list[PersonUseOut]:
    return [
        PersonUseOut(
            person=UsePersonOut(id=p.user.id, username=p.user.username) if p.user else None,
            grams_used=_grams(p.used),
            filament_cost=_cost(p.used),
        )
        for p in found
    ]


# --- How long spools stay open (#384) ---------------------------------------------------------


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
    filament_cost: FilamentCostOut = Field(description="Over the whole range")
    spools_emptied: int = Field(description="Over the whole range")
    periods: list[PeriodOut] = Field(description="Every period in the range, oldest first")
    by_product: list[ProductUseOut] = Field(
        description="Each product with use in the range, most used first"
    )
    by_line: list[GroupUseOut] = Field(
        description="By filament line, a product with no known line under its material; "
        "most used first"
    )
    by_material: list[GroupUseOut] = Field(
        description="By material (the products' filament type), most used first"
    )
    by_person: list[PersonUseOut] = Field(
        description="Each person with use in the range, most used first, then Unassigned "
        "(person null): jobs linked to a request are its requester's, other jobs their "
        "person set by hand"
    )
    open_durations: list[OpenDurationOut] = Field(
        description="Per product with spools emptied in the range, by product name"
    )
    open_now: list[OpenNowOut] = Field(
        description="The spools Open now, whatever the range, oldest first"
    )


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
        by_product=_by_product(found.by_product),
        by_line=_by_group(found.by_product.lines),
        by_material=_by_group(found.by_product.materials),
        by_person=_by_person(found.by_person),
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
    """Grams used, filament cost and spools emptied per day, week or month in TZ, from `from`
    to `to`, both included; use by product, filament line and material; and each person's
    use. The range defaults to the 12 months up to today, this month included. Also how long
    spools stay open: each product's median days from Opened to Empty over its spools emptied
    in the range, and the spools Open now."""
    requesters: JobRequesters = request.app.state.job_requesters
    store: SettingsStore = request.app.state.settings_store
    zone = ZoneInfo(store.time_zone())
    last = to or datetime.now(zone).date()
    first = first or months_before(last, 11)
    if first > last:
        raise _refuse("from", "The first day must not be after the last.")
    if (last - first).days > MAX_DAYS:
        raise _refuse("from", "The range can be at most 10 years.")
    return _out(stats(session, StatsRange(first, last, group, zone), requesters=requesters))
