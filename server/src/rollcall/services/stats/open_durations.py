"""How long spools stay open (#384): per product, the median days from Opened to Empty over its
spools emptied in a range; and the spools Open now, oldest first, with days open.

Days are calendar days in `TZ`. A spool's Opened and Empty times are the ones its events in
effect give it, so undone events are ignored.
"""

from collections import defaultdict
from dataclasses import dataclass
from datetime import date, datetime
from statistics import median
from zoneinfo import ZoneInfo

from sqlalchemy import select
from sqlalchemy.orm import Session, selectinload

from rollcall.db.models import Product, Spool
from rollcall.domain.enums import SpoolState
from rollcall.services.stats.periods import local_day


@dataclass(frozen=True)
class ProductOpenDays:
    """A product's median days from Opened to Empty, over `spools` spools."""

    product: Product
    median_days: float
    spools: int


@dataclass(frozen=True)
class OpenNow:
    spool: Spool
    opened_at: datetime
    days_open: int


def _days(opened_at: datetime, last: date, zone: ZoneInfo) -> int:
    return (last - local_day(opened_at, zone)).days


def open_days_by_product(emptied: list[Spool], zone: ZoneInfo) -> list[ProductOpenDays]:
    """The median days open of each product's spools in `emptied`, by product name."""
    days: dict[int, list[int]] = defaultdict(list)
    products: dict[int, Product] = {}
    for spool in emptied:
        # An Empty spool's events always give it an Opened time (an Empty implies one).
        assert spool.opened_at is not None  # noqa: S101
        assert spool.emptied_at is not None  # noqa: S101 - selected for it
        days[spool.product_id].append(
            _days(spool.opened_at, local_day(spool.emptied_at, zone), zone)
        )
        products[spool.product_id] = spool.product
    return sorted(
        (
            ProductOpenDays(products[pid], float(median(found)), len(found))
            for pid, found in days.items()
        ),
        key=lambda d: (d.product.display_name, d.product.id),
    )


def open_now(session: Session, zone: ZoneInfo, today: date) -> list[OpenNow]:
    """The spools Open now, oldest first, with days open up to `today`."""
    spools = session.scalars(
        select(Spool)
        .where(Spool.state == SpoolState.OPEN, Spool.opened_at.is_not(None))
        .options(selectinload(Spool.product))
        .order_by(Spool.opened_at, Spool.id)
    )
    return [
        OpenNow(spool, spool.opened_at, _days(spool.opened_at, today, zone))
        for spool in spools
        if spool.opened_at is not None
    ]
