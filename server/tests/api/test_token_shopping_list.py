"""The shopping list says "by" the name of the machine token that made a change, even once it is
revoked, or "a token" where none is recorded (#341)."""

import pytest
from api_helpers import make_token, revoke_token, shown_shopping_list
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from stock_helpers import saved

from rollcall.db.models import Product
from rollcall.db.shopping_models import HandReason, ShoppingHistory, Suggestion
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role, ShoppingAction
from rollcall.services.shopping_list import add_by_hand


@pytest.fixture
def ha(client: TestClient) -> dict:
    return make_token(client, Role.EDITOR, name="Kitchen HA")


@pytest.fixture
def black(db: Session) -> Product:
    product = Product(
        filament_type="PLA", color_rgba="000000FF", display_name="Black", provisional=True
    )
    db.add(product)
    db.commit()
    return product


def _item(body: dict) -> dict:
    [item] = [i for line in body["lines"] for i in line["items"]] + body["not_in_catalog"]
    return item


def test_the_token_name_still_shows_once_the_token_is_revoked(
    client: TestClient, ha: dict, black: Product
) -> None:
    with saved(client) as session:
        product = session.get_one(Product, black.id)
        add_by_hand(session, product, 2, None, utcnow(), machine_token_id=ha["id"])

    revoke_token(client, ha["id"])

    item = _item(shown_shopping_list(client))
    assert item["reasons"][0]["by"] == "Kitchen HA"
    assert item["shopping_history"][0]["by"] == "Kitchen HA"


def test_what_a_token_did_before_tokens_were_recorded_is_by_a_token(
    client: TestClient, db: Session, black: Product
) -> None:
    # As stored before #341: no user and no token.
    db.add(HandReason(product_id=black.id, spools=2))
    db.add(
        ShoppingHistory(
            product_id=black.id, action=ShoppingAction.ADDED_BY_HAND, spools=2, on_order=0
        )
    )
    db.commit()

    item = _item(shown_shopping_list(client))

    assert item["reasons"][0]["by"] == "a token"
    assert item["shopping_history"][0]["by"] == "a token"


def test_a_suggestion_a_token_made_before_tokens_were_recorded_is_by_a_token(
    client: TestClient, db: Session, black: Product
) -> None:
    db.add(Suggestion(product_id=black.id, spools=1))
    db.commit()

    [waiting] = shown_shopping_list(client)["suggestions"]

    assert waiting["by"] == "a token"
