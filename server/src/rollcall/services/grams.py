"""A spool's net weight and grams left (ADR-0019): figures on the spool, not events.

- Net weight comes from the tag's filament weight. A spool with none takes its product's
  catalog color's size weight when all that color's sizes weigh the same, otherwise 1000 g.
- Grams left is the net weight on Received, including a spool first scanned or marked Opened
  (received and opened in one step); opening a received spool keeps it. A spool the AMS sees
  first takes it from the remaining % only, and stays unknown without one. It is net weight
  x remaining % whenever the AMS writes a new remaining %.
- A new figure from the AMS is a stock change (ADR-0020).

Callers own the transaction: nothing here commits.

The Rust front door has the same rules, and an Admin's edits by hand, in
`server-rs/src/spools/grams.rs`. A change to one is made in both.
"""

from sqlalchemy import select
from sqlalchemy.orm import Session, object_session

from rollcall.db.catalog_models import CatalogSize
from rollcall.db.models import Product, Spool
from rollcall.services import stock_changes

FALLBACK_NET_WEIGHT_G = 1000
MAX_NET_WEIGHT_G = 10_000


def fallback_net_weight(session: Session, product: Product) -> int:
    """The net weight of a spool without a tag weight."""
    color = product.catalog_manual_uuid or product.catalog_auto_uuid
    if color is None:
        return FALLBACK_NET_WEIGHT_G
    # Several sizes of one weight (a refill and a spool, say) still give one weight.
    weights = set(
        session.scalars(
            select(CatalogSize.filament_weight).where(CatalogSize.variant_uuid == color)
        )
    )
    return round(weights.pop()) if len(weights) == 1 else FALLBACK_NET_WEIGHT_G


def give_fallback_net_weight(session: Session, spool: Spool) -> None:
    """A new spool with no tag weight takes the fallback."""
    if spool.net_weight_g is None:
        spool.net_weight_g = fallback_net_weight(session, spool.product)


def received(spool: Spool) -> None:
    """Received: the spool is full."""
    spool.grams_left_g = spool.net_weight_g


def from_remaining_pct(spool: Spool) -> None:
    """The AMS wrote a new remaining %: grams left follows it, over any hand figure."""
    if spool.net_weight_g is not None and spool.remaining_pct is not None:
        spool.grams_left_g = round(spool.net_weight_g * spool.remaining_pct / 100)
        _changed(spool)


def _changed(spool: Spool) -> None:
    session = object_session(spool)
    if session is not None:
        stock_changes.changed(session)
