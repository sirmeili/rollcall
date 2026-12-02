"""A price on a scan (#380): it sets the spool price only when the scan receives the spool."""

from typing import Any

import pytest
from api_helpers import CSRF, bearer, scan, scan_body, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient

from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role


@pytest.fixture
def editor(app: FastAPI, client: TestClient) -> TestClient:
    return signed_in(app, Role.EDITOR, username="editor")


def _spool_price(editor: TestClient, result: dict[str, Any]) -> Any:
    spool = editor.get(f"/api/v1/spools/{result['spool']['id']}").json()
    return spool["spool_price_minor"]


@pytest.mark.parametrize("action", ["received", "opened", "empty"])
def test_a_scan_that_receives_the_spool_sets_its_price(
    client: TestClient, token: str, editor: TestClient, action: str
) -> None:
    result = scan(client, token, SyntheticTag(), action, price_minor=2499)

    assert _spool_price(editor, result) == 2499


def test_a_scan_with_no_price_leaves_the_spool_unpriced(
    client: TestClient, token: str, editor: TestClient
) -> None:
    result = scan(client, token, SyntheticTag(), "received")

    assert _spool_price(editor, result) is None


@pytest.mark.parametrize(("first", "then"), [("received", "opened"), ("received", "received")])
def test_a_price_on_a_spool_already_received_is_ignored(
    client: TestClient, token: str, editor: TestClient, first: str, then: str
) -> None:
    tag = SyntheticTag()
    scan(client, token, tag, first, price_minor=2499)

    result = scan(client, token, tag, then, price_minor=1999)

    assert _spool_price(editor, result) == 2499


def test_a_new_on_an_open_spool_does_not_set_its_price(
    client: TestClient, token: str, editor: TestClient
) -> None:
    tag = SyntheticTag()
    scan(client, token, tag, "opened")

    result = scan(client, token, tag, "received", price_minor=1999)

    assert result["feedback"] == "flagged"
    assert _spool_price(editor, result) is None


def test_a_placeholder_received_by_hand_keeps_its_price_when_scanned(
    client: TestClient, token: str, editor: TestClient
) -> None:
    # The first Received makes the product; a hand spool of it is then a placeholder.
    first = scan(client, token, SyntheticTag(), "received")
    placeholder = editor.post(
        "/api/v1/spools", json={"product_id": first["product"]["id"]}, headers=CSRF
    ).json()["id"]
    editor.patch(f"/api/v1/spools/{placeholder}", json={"spool_price_minor": 1450}, headers=CSRF)

    result = scan(client, token, SyntheticTag(), "received", price_minor=1999)

    assert result["spool"]["id"] == placeholder
    assert _spool_price(editor, result) == 1450


def test_a_retried_scan_keeps_the_first_price(
    client: TestClient, token: str, editor: TestClient
) -> None:
    body = scan_body(SyntheticTag(), "received", price_minor=2499)
    first = client.post("/api/v1/scans", json=body, headers=bearer(token)).json()

    client.post("/api/v1/scans", json=body, headers=bearer(token))

    assert _spool_price(editor, first) == 2499


def test_a_price_on_a_lookup_writes_nothing(client: TestClient, token: str) -> None:
    result = scan(client, token, SyntheticTag(), "lookup", price_minor=2499)

    assert result["spool"] is None


def test_a_lookup_gives_the_products_default_price(
    client: TestClient, token: str, editor: TestClient
) -> None:
    tag = SyntheticTag()
    assert scan(client, token, tag, "lookup")["product"]["default_price_minor"] is None
    product_id = scan(client, token, SyntheticTag(), "received")["product"]["id"]
    body = {"default_price_minor": 1999}
    editor.patch(f"/api/v1/products/{product_id}", json=body, headers=CSRF)

    result = scan(client, token, tag, "lookup")

    assert result["product"]["default_price_minor"] == 1999


@pytest.mark.parametrize(
    ("price", "error_type"),
    [
        (-1, "greater_than_equal"),
        (10_000_001, "less_than_equal"),
        (24.99, "int_type"),
        ("2499", "int_type"),
        (True, "int_type"),
    ],
)
def test_an_invalid_price_is_rejected(
    client: TestClient, token: str, price: object, error_type: str
) -> None:
    body = scan_body(SyntheticTag(), "received", price_minor=price)

    response = client.post("/api/v1/scans", json=body, headers=bearer(token))

    assert response.status_code == 422
    [error] = response.json()["detail"]
    assert error["loc"][-1] == "price_minor"
    assert error["type"] == error_type
