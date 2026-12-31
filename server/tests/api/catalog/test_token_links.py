"""Who a catalog link says it was linked by, when no one is recorded (#341)."""

from typing import Any

import pytest
from api_helpers import (
    shown_product,
    shown_products,
)
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from stock_helpers import Roll, scan

from rollcall.db.models import Product
from rollcall.db.types import utcnow


@pytest.fixture
def product_id(client: TestClient, token: str, catalog: None) -> int:
    """A scanned PLA Basic Black, linked from its tag."""
    scan(client, token, Roll(variant_id="A00-K0"), "received")
    return shown_products(client)[0]["id"]


def _read(client: TestClient, product_id: int) -> dict[str, Any]:
    return shown_product(client, product_id)["product"]["catalog_link"]


def test_a_link_a_token_set_before_tokens_were_recorded_is_linked_by_a_token(
    client: TestClient, db: Session, product_id: int
) -> None:
    # As stored before #341: a manual link with no user and no token.
    product = db.get_one(Product, product_id)
    product.catalog_manual_uuid, product.catalog_manual_at = "var-jade", utcnow()
    db.commit()

    assert _read(client, product_id)["linked_by"] == "a token"


def test_a_link_from_the_tag_is_linked_by_no_one(client: TestClient, product_id: int) -> None:
    assert _read(client, product_id)["linked_by"] is None
