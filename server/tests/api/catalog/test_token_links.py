"""A manual catalog link a machine token sets records the token, and the link names it, even
once it is revoked (#341)."""

from typing import Any

import pytest
from api_helpers import admin, bearer, scan
from fastapi.testclient import TestClient
from ofdb_fake import refresh
from sqlalchemy.orm import Session
from test_machine_tokens import make_token

from rollcall.db.models import Product
from rollcall.db.types import utcnow
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role


@pytest.fixture
def product_id(client: TestClient, token: str) -> int:
    """A scanned PLA Basic Black, linked from its tag by the sync."""
    scan(client, token, SyntheticTag(variant_id="A00-K0"), "received")
    refresh(client)
    return client.get("/api/v1/products", headers=admin()).json()[0]["id"]


def _read(client: TestClient, product_id: int) -> dict[str, Any]:
    return client.get(f"/api/v1/products/{product_id}", headers=admin()).json()["product"][
        "catalog_link"
    ]


def test_a_link_a_token_sets_is_linked_by_the_token(client: TestClient, product_id: int) -> None:
    ha = make_token(client, Role.EDITOR, name="Kitchen HA")

    response = client.patch(
        f"/api/v1/products/{product_id}",
        json={"catalog_color": "var-jade"},
        headers=bearer(ha["token"]),
    )

    assert response.status_code == 200, response.text
    assert response.json()["catalog_link"]["linked_by"] == "Kitchen HA"
    assert client.delete(f"/api/v1/tokens/{ha['id']}", headers=admin()).status_code == 204
    assert _read(client, product_id)["linked_by"] == "Kitchen HA"


def test_a_from_the_catalog_product_a_token_adds_is_linked_by_the_token(
    client: TestClient,
) -> None:
    refresh(client)
    ha = make_token(client, Role.EDITOR, name="Kitchen HA")

    body = client.post(
        "/api/v1/shopping-list/hand-reasons",
        json={"catalog_color": "var-jade", "spools": 1},
        headers=bearer(ha["token"]),
    ).json()

    [line] = body["lines"]
    [item] = line["items"]
    assert item["product"]["catalog_link"]["linked_by"] == "Kitchen HA"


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
