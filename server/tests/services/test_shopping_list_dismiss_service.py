"""Inventory's shopping list service, called directly: Dismiss setting an item aside until more
of it is needed."""

import shopping_by_hand
from sqlalchemy.orm import Session
from test_shopping_list_service import items, product

from rollcall.db.models import Product, Spool
from rollcall.domain.enums import SpoolState
from rollcall.services import shopping_list
from rollcall.services.shopping_list import LowStock


def dismiss_now(session: Session, product: Product) -> None:
    item = shopping_list.read(session).find(product.id)
    assert item is not None
    shopping_by_hand.dismiss(session, product.id, item.need)


def use_one(session: Session, product: Product) -> None:
    """Open one of the product's Sealed spools, so it needs one spool more."""
    spool = next(s for s in product.spools if s.state is SpoolState.SEALED)
    spool.state = SpoolState.OPEN
    session.flush()


def test_a_dismissed_item_is_hidden_from_the_list(session: Session) -> None:
    black = product(session, "Black", threshold=2, sealed=1)

    dismiss_now(session, black)

    assert items(session) == {}


def test_a_dismissed_item_is_listed_under_dismissed(session: Session) -> None:
    black = product(session, "Black", threshold=2, sealed=1)

    dismiss_now(session, black)

    [item] = shopping_list.read(session).dismissed
    assert item.product.id == black.id
    assert item.dismissed_need == 2
    assert item.reasons == [LowStock(spools=2, sealed=1, threshold=2)]


def test_a_dismissed_item_stays_hidden_while_its_need_is_no_higher(session: Session) -> None:
    black = product(session, "Black", threshold=3, sealed=1)
    dismiss_now(session, black)
    session.add(Spool(product=black, state=SpoolState.SEALED))
    session.flush()

    assert items(session) == {}
    [item] = shopping_list.read(session).dismissed
    assert (item.need, item.dismissed_need) == (2, 3)


def test_a_dismissed_item_comes_back_once_its_need_is_higher_showing_whats_new(
    session: Session,
) -> None:
    black = product(session, "Black", threshold=2, sealed=2)
    dismiss_now(session, black)

    use_one(session, black)

    assert items(session) == {"Black": 2}
    item = shopping_list.read(session).find(black.id)
    assert item is not None
    assert item.new_since_dismissal == 1
    assert shopping_list.read(session).dismissed == []


def test_an_item_never_dismissed_has_nothing_new(session: Session) -> None:
    black = product(session, "Black", threshold=2, sealed=1)

    item = shopping_list.read(session).find(black.id)

    assert item is not None
    assert item.new_since_dismissal is None


def test_a_dismissal_is_cleared_once_the_need_reaches_0(session: Session) -> None:
    black = product(session, "Black", threshold=2, sealed=1)
    dismiss_now(session, black)
    for _ in range(2):
        session.add(Spool(product=black, state=SpoolState.SEALED))
    session.flush()
    assert items(session) == {}

    # Low again, by less than when it was dismissed: the need starts fresh.
    for _ in range(2):
        use_one(session, black)

    assert items(session) == {"Black": 2}
    item = shopping_list.read(session).find(black.id)
    assert item is not None
    assert item.dismissed_need is None


def test_a_dismissed_item_on_order_stays_hidden(session: Session) -> None:
    black = product(session, "Black", threshold=2, sealed=1)
    shopping_by_hand.set_on_order(session, black.id, 1)

    dismiss_now(session, black)

    assert items(session) == {}
    [item] = shopping_list.read(session).dismissed
    assert (item.on_order, item.dismissed_need) == (1, 2)


def test_an_item_needing_nothing_but_on_order_keeps_no_dismissal(session: Session) -> None:
    black = product(session, "Black", threshold=2, sealed=1)
    shopping_by_hand.set_on_order(session, black.id, 1)
    dismiss_now(session, black)
    for _ in range(2):
        session.add(Spool(product=black, state=SpoolState.SEALED))
    session.flush()

    # Still on order, so on the list, with its dismissal forgotten.
    assert items(session) == {"Black": 0}
    for _ in range(2):
        use_one(session, black)
    item = shopping_list.read(session).find(black.id)
    assert item is not None
    assert (item.dismissed_need, item.hidden) == (None, False)
