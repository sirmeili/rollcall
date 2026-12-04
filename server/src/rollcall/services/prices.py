"""Spool prices (#377): a spool's own price, else its product's default price.

Prices are whole minor units (cents for USD) of the one currency setting, which is for
display only. A spool with neither price has no price, never 0.
"""

from dataclasses import dataclass
from enum import StrEnum

from rollcall.db.models import Spool

# The highest price accepted, in minor units: 100,000.00 in a currency with cents.
MAX_PRICE_MINOR = 10_000_000


class PriceSource(StrEnum):
    SPOOL = "spool"
    DEFAULT = "default"


@dataclass(frozen=True)
class Price:
    minor: int
    source: PriceSource


def effective_price(spool: Spool) -> Price | None:
    """The spool's own price, else its product's default price, else None."""
    if spool.spool_price_minor is not None:
        return Price(spool.spool_price_minor, PriceSource.SPOOL)
    default = spool.product.default_price_minor
    if default is not None:
        return Price(default, PriceSource.DEFAULT)
    return None
