"""Available grams per product on the stock summary (#163)."""

from typing import Any

import pytest
from api_helpers import shown_inventory, shown_product
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import approve, person, stock, submitted
from sqlalchemy import update
from sqlalchemy.orm import Session

from rollcall.db.models import Spool
from rollcall.domain.enums import Role, SpoolState


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


def _product_choice(product_id: int) -> list[dict[str, Any]]:
    return [{"product_id": product_id, "note": ""}]


def _summary(client: TestClient, product_id: int) -> dict[str, Any]:
    return next(p for p in shown_inventory(client) if p["product"]["id"] == product_id)


def test_the_stock_summary_has_each_products_grams_not_held(
    client: TestClient, token: str, sam: TestClient, frank: TestClient
) -> None:
    pla = stock(client, token, "000000FF", "PLA", "received")
    stock(client, token, "000000FF", "PLA", "received")
    approve(frank, submitted(sam, choices=_product_choice(pla)), grams=300)

    summary = _summary(client, pla)

    assert (summary["available_g"], summary["available_unknown"]) == (1700, False)
    product = shown_product(client, pla)
    assert (product["available_g"], product["available_unknown"]) == (1700, False)


def test_an_open_spool_with_unknown_grams_makes_its_products_grams_unknown(
    client: TestClient, token: str, db: Session
) -> None:
    pla = stock(client, token, "000000FF", "PLA", "received", "opened")
    stock(client, token, "000000FF", "PLA", "received")
    db.execute(update(Spool).where(Spool.state == SpoolState.OPEN).values(grams_left_g=None))
    db.commit()

    summary = _summary(client, pla)

    assert (summary["available_g"], summary["available_unknown"]) == (1000, True)
