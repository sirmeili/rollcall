import json
from datetime import UTC, datetime

from ha_helpers import add_product, add_spools
from sqlalchemy.orm import Session

from rollcall.db.models import Event, Spool, Tag
from rollcall.db.shopping_models import (
    DuplicateCandidate,
    PossibleDuplicate,
    ShoppingListItemRow,
)
from rollcall.domain.enums import DuplicateState, EventSource, EventType, SpoolState
from rollcall.ha.entities import LOW_STOCK_TOPIC, changes, messages
from rollcall.ha.snapshot import ProductState, take_snapshot
from rollcall.services import shopping_list
from rollcall.services.events import append_event, revert_event


def test_counts_low_stock_and_review(session: Session) -> None:
    black = add_product(session, "Black PLA Basic", low_stock_threshold=2)
    white = add_product(session, "White PETG", filament_type="PETG", color_rgba="FFFFFFFF")
    add_spools(session, black, SpoolState.SEALED, 2)
    add_spools(session, black, SpoolState.OPEN)
    add_spools(session, white, SpoolState.SEALED, 3)
    add_spools(session, white, SpoolState.EMPTY)
    # One of each kind of review item: a flagged event, an unknown tag, a likely-empty spool.
    spool = Spool(product_id=white.id, state=SpoolState.OPEN, remaining_pct=0)
    session.add(spool)
    session.flush()
    session.add(
        Event(
            spool_id=spool.id,
            type=EventType.OPENED,
            source=EventSource.UI,
            occurred_at=datetime(2026, 11, 1, tzinfo=UTC),
            flagged=True,
        )
    )
    session.add(Tag(uid="0A0B0C0D"))
    # Black has 2 spools on order; White has no shopping list item.
    session.add(ShoppingListItemRow(product_id=black.id, on_order=2))
    session.flush()

    snapshot = take_snapshot(session)

    assert snapshot.products == (
        ProductState(black.id, "Black PLA Basic", "PLA", "000000FF", 2, 1, True, 2, on_order=2),
        ProductState(white.id, "White PETG", "PETG", "FFFFFFFF", 3, 1, False, 0, on_order=0),
    )
    assert (snapshot.total_sealed, snapshot.total_open, snapshot.total_spools) == (5, 2, 7)
    assert [p.name for p in snapshot.low_stock] == ["Black PLA Basic"]
    assert snapshot.in_review == 3


def test_an_empty_database(session: Session) -> None:
    snapshot = take_snapshot(session)
    assert (snapshot.products, snapshot.total_spools, snapshot.in_review) == ((), 0, 0)
    assert snapshot.low_stock == ()


def test_possible_duplicates_waiting_count_in_review(session: Session) -> None:
    scanned = add_product(session, "PLA Basic #050505", color_rgba="050505FF")
    waiting = add_product(
        session, "Black PLA Basic", material_id=None, variant_id=None, from_catalog=True
    )
    for state in (DuplicateState.OPEN, DuplicateState.KEPT_SEPARATE):
        session.add(
            PossibleDuplicate(
                product_id=scanned.id,
                state=state,
                candidates=[DuplicateCandidate(product_id=waiting.id)],
            )
        )
    session.flush()

    assert take_snapshot(session).in_review == 1


def test_on_order_changes_what_home_assistant_is_sent(session: Session) -> None:
    """Ordered, a change to on order, an arrival and its undo each change the low stock
    message, so the publisher sends it again."""
    black = add_product(session, "Black PLA Basic", low_stock_threshold=2)
    add_spools(session, black, SpoolState.SEALED)
    now = datetime(2026, 11, 30, tzinfo=UTC)
    published = messages(take_snapshot(session), "homeassistant")

    def sent_on_order() -> int:
        """Flush, take the snapshot, check the low stock message changed, and read on order."""
        nonlocal published
        session.flush()
        current = messages(take_snapshot(session), "homeassistant")
        assert (LOW_STOCK_TOPIC, current[LOW_STOCK_TOPIC]) in changes(published, current)
        published = current
        return json.loads(current[LOW_STOCK_TOPIC])["products"][0]["on_order"]

    shopping_list.ordered(session, black, 3, None, now)
    assert sent_on_order() == 3
    shopping_list.set_on_order(session, black, 2, None, now)
    assert sent_on_order() == 2
    spool = Spool(product_id=black.id)
    session.add(spool)
    session.flush()
    arrival = append_event(session, spool, EventType.RECEIVED, EventSource.UI, now)
    assert sent_on_order() == 1
    revert_event(session, arrival.event, EventSource.UI, now)
    assert sent_on_order() == 2
