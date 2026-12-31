"""Inventory's shopping list service, called directly: Viewers' suggestions, which count toward
nothing while they wait."""

from datetime import UTC, datetime, timedelta

import pytest
from sqlalchemy.orm import Session
from test_shopping_list_service import catalog_line, items, product

from rollcall.db.models import User
from rollcall.db.shopping_models import Suggestion
from rollcall.domain.enums import Role
from rollcall.services.accounts import create_user
from rollcall.services.shopping_list import open_suggestions

NOW = datetime(2026, 11, 21, 12, 0, tzinfo=UTC)
LATER = NOW + timedelta(hours=1)


@pytest.fixture
def vic(session: Session) -> User:
    return create(session, "vic", Role.VIEWER)


def create(session: Session, name: str, role: Role) -> User:
    return create_user(session, name, "a long enough password", role)


def suggest(
    session: Session, spools: int, user_id: int | None, at: datetime, **what: int | str
) -> None:
    session.add(Suggestion(spools=spools, suggested_by=user_id, suggested_at=at, **what))
    session.flush()


def test_a_suggested_product_waits_in_the_suggestions(session: Session, vic: User) -> None:
    black = product(session, "Black", threshold=0)

    suggest(session, 2, vic.id, NOW, product_id=black.id)

    [waiting] = open_suggestions(session)
    assert waiting.product is not None and waiting.product.id == black.id
    assert waiting.color is None
    assert (waiting.spools, waiting.by, waiting.at) == (2, "vic", NOW)


def test_a_suggestion_counts_toward_nothing(session: Session, vic: User) -> None:
    black = product(session, "Black", threshold=0)
    low = product(session, "Low", threshold=2, sealed=1)

    suggest(session, 2, vic.id, NOW, product_id=black.id)
    suggest(session, 5, vic.id, NOW, product_id=low.id)

    assert items(session) == {"Low": 2}


def test_a_suggested_catalog_color_with_no_product_waits_as_the_color(
    session: Session, vic: User
) -> None:
    catalog_line(session, "PLA Basic", {"jade": "10100"})

    suggest(session, 1, vic.id, NOW, catalog_uuid="jade")

    [waiting] = open_suggestions(session)
    assert waiting.product is None
    assert waiting.color is not None
    assert (waiting.color.uuid, waiting.color.line, waiting.color.bambu_code) == (
        "jade",
        "PLA Basic",
        "10100",
    )


def test_suggestions_wait_oldest_first(session: Session, vic: User) -> None:
    black = product(session, "Black", threshold=0)
    white = product(session, "White", threshold=0)
    suggest(session, 1, vic.id, LATER, product_id=white.id)
    suggest(session, 1, None, NOW, product_id=black.id)

    assert [s.product.display_name for s in open_suggestions(session) if s.product] == [
        "Black",
        "White",
    ]
    assert open_suggestions(session)[0].by == "a token"
