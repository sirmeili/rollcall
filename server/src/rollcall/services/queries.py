"""Read-only queries on the stock and its events. Nothing here writes."""

from collections import defaultdict
from dataclasses import dataclass

from sqlalchemy import Select, func, select
from sqlalchemy.orm import Session, selectinload

from rollcall.db.models import Event, PrinterSlot, Product, Spool, Tag
from rollcall.domain.enums import EventType, SpoolState

UNKNOWN = "unknown"


def is_nearly_out(spool: Spool) -> bool:
    """Open, reported by the AMS, and at or below the product's nearly-out %."""
    return (
        spool.state is SpoolState.OPEN
        and spool.remaining_pct is not None
        and spool.remaining_pct <= spool.product.nearly_out_pct
    )


def is_almost_gone(spool: Spool) -> bool:
    """Open, reported by the AMS, and at or below the product's almost-gone %, unless that
    is 0 (off). The almost-gone % is lower than the nearly-out %, so it is nearly out too."""
    return (
        spool.state is SpoolState.OPEN
        and spool.remaining_pct is not None
        and spool.product.almost_gone_pct > 0
        and spool.remaining_pct <= spool.product.almost_gone_pct
    )


def nearly_out_in_ams(session: Session) -> list[Spool]:
    """The spools loaded in an AMS that are nearly out, with their product and slots."""
    loaded = select(PrinterSlot.spool_id).where(PrinterSlot.spool_id.is_not(None))
    found = session.scalars(
        select(Spool)
        .where(Spool.id.in_(loaded), Spool.state == SpoolState.OPEN)
        .options(
            selectinload(Spool.product),
            selectinload(Spool.slots).selectinload(PrinterSlot.printer),
        )
        .order_by(Spool.id)
    )
    return [spool for spool in found if is_nearly_out(spool)]


@dataclass(frozen=True)
class ProductCounts:
    product: Product
    counts: dict[str, int]
    open_spools: tuple[Spool, ...] = ()

    @property
    def low_stock(self) -> bool:
        threshold = self.product.low_stock_threshold
        return threshold > 0 and self.counts.get(SpoolState.SEALED, 0) <= threshold


def _counts_by_product(session: Session) -> dict[int, dict[str, int]]:
    rows = session.execute(
        select(Spool.product_id, Spool.state, func.count()).group_by(Spool.product_id, Spool.state)
    )
    counts: dict[int, dict[str, int]] = defaultdict(dict)
    for product_id, state, count in rows:
        counts[product_id][state.value if state else UNKNOWN] = count
    return counts


def _open_by_product(session: Session) -> dict[int, list[Spool]]:
    query = (
        select(Spool)
        .where(Spool.state == SpoolState.OPEN)
        .options(selectinload(Spool.product))
        .order_by(Spool.opened_at, Spool.id)
    )
    spools: dict[int, list[Spool]] = defaultdict(list)
    for spool in session.scalars(query):
        spools[spool.product_id].append(spool)
    return spools


def _name_key(product: Product) -> tuple[str, int]:
    return product.display_name.lower(), product.id


def inventory(session: Session) -> list[ProductCounts]:
    """Every product with its spool counts, by name, including products with no spools left."""
    counts = _counts_by_product(session)
    open_spools = _open_by_product(session)
    items = [
        ProductCounts(p, counts.get(p.id, {}), tuple(open_spools.get(p.id, ())))
        for p in session.scalars(select(Product))
    ]
    return sorted(items, key=lambda item: _name_key(item.product))


def _event_query() -> Select[tuple[Event]]:
    return select(Event).options(
        selectinload(Event.spool).selectinload(Spool.product),
        selectinload(Event.device),
        selectinload(Event.user),
        selectinload(Event.reviewer),
    )


def _newest_first(query: Select[tuple[Event]]) -> Select[tuple[Event]]:
    return query.order_by(Event.recorded_at.desc(), Event.id)


def spool_events(session: Session, spool: Spool) -> list[Event]:
    return list(session.scalars(_newest_first(_event_query().where(Event.spool_id == spool.id))))


def flagged_events(session: Session) -> list[Event]:
    """Flagged events still in effect and not yet accepted. Undoing or accepting a flagged
    event takes it out of Review."""
    query = _event_query().where(
        Event.flagged.is_(True),
        Event.reverted_by.is_(None),
        Event.reviewed_at.is_(None),
        Event.type != EventType.REVERT,
    )
    return list(session.scalars(_newest_first(query)))


def unidentified_tags(session: Session) -> list[Tag]:
    query = (
        select(Tag)
        .where(Tag.spool_id.is_(None), Tag.dismissed_at.is_(None))
        .order_by(Tag.first_seen_at.desc(), Tag.id)
    )
    return list(session.scalars(query))


def likely_empty(session: Session) -> list[Spool]:
    """Open spools the AMS reports at 0%, unless the suggestion was dismissed."""
    query = (
        select(Spool)
        .where(
            Spool.state == SpoolState.OPEN,
            Spool.remaining_pct == 0,
            Spool.likely_empty_dismissed_at.is_(None),
        )
        .options(selectinload(Spool.product))
        .order_by(Spool.opened_at, Spool.id)
    )
    return list(session.scalars(query))
