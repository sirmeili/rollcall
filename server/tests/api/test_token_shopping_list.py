"""Shopping list writes made with a machine token record the token, and the list says "by"
the token's name, even once it is revoked (#341)."""

import pytest
from api_helpers import CSRF, admin, bearer, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from test_machine_tokens import make_token
from test_shopping_list import LIST

from rollcall.db.models import Product
from rollcall.db.shopping_models import HandReason, ShoppingHistory, Suggestion
from rollcall.domain.enums import Role, ShoppingAction

HAND = f"{LIST}/hand-reasons"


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


def test_spools_added_by_hand_with_a_token_are_by_the_token(
    client: TestClient, ha: dict, black: Product
) -> None:
    response = client.post(
        HAND, json={"product_id": black.id, "spools": 2}, headers=bearer(ha["token"])
    )

    assert response.status_code == 200, response.text
    item = _item(response.json())
    [reason] = item["reasons"]
    assert (reason["kind"], reason["by"]) == ("hand", "Kitchen HA")
    [entry] = item["shopping_history"]
    assert (entry["action"], entry["by"]) == ("added_by_hand", "Kitchen HA")


def test_each_shopping_list_history_entry_a_token_makes_is_by_the_token(
    client: TestClient, db: Session, ha: dict, black: Product
) -> None:
    black.low_stock_threshold = 1  # on the list as low on stock, so it can be brought back
    db.commit()
    token = bearer(ha["token"])
    client.post(f"{LIST}/items/{black.id}/dismiss", headers=token)
    client.post(f"{LIST}/items/{black.id}/bring-back", headers=token)
    client.post(f"{LIST}/items/{black.id}/ordered", json={"spools": 1}, headers=token)
    client.put(f"{LIST}/items/{black.id}/on-order", json={"on_order": 2}, headers=token)
    client.put(f"{LIST}/items/{black.id}/size", json={"size_g": 500}, headers=token)

    item = _item(client.get(LIST, headers=admin()).json())

    assert [(e["action"], e["by"]) for e in item["shopping_history"]] == [
        ("size_changed", "Kitchen HA"),
        ("on_order_changed", "Kitchen HA"),
        ("ordered", "Kitchen HA"),
        ("brought_back", "Kitchen HA"),
        ("dismissed", "Kitchen HA"),
    ]


def test_removing_a_hand_reason_with_a_token_is_by_the_token(
    client: TestClient, ha: dict, black: Product
) -> None:
    client.post(HAND, json={"product_id": black.id, "spools": 2}, headers=admin())
    [reason] = _item(client.get(LIST, headers=admin()).json())["reasons"]
    client.post(HAND, json={"product_id": black.id, "spools": 1}, headers=admin())

    body = client.delete(f"{HAND}/{reason['id']}", headers=bearer(ha["token"])).json()

    removed = _item(body)["shopping_history"][0]
    assert (removed["action"], removed["by"]) == ("removed_by_hand", "Kitchen HA")


def test_the_token_name_still_shows_once_the_token_is_revoked(
    client: TestClient, ha: dict, black: Product
) -> None:
    client.post(HAND, json={"product_id": black.id, "spools": 2}, headers=bearer(ha["token"]))

    assert client.delete(f"/api/v1/tokens/{ha['id']}", headers=admin()).status_code == 204

    item = _item(client.get(LIST, headers=admin()).json())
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

    item = _item(client.get(LIST, headers=admin()).json())

    assert item["reasons"][0]["by"] == "a token"
    assert item["shopping_history"][0]["by"] == "a token"


def test_the_admin_token_is_a_token(client: TestClient, black: Product) -> None:
    body = client.post(HAND, json={"product_id": black.id, "spools": 2}, headers=admin()).json()

    item = _item(body)
    assert (item["reasons"][0]["by"], item["shopping_history"][0]["by"]) == ("a token", "a token")


def test_a_persons_shopping_list_writes_are_unchanged(
    app: FastAPI, client: TestClient, black: Product
) -> None:
    person = signed_in(app, Role.EDITOR, username="frank")

    body = person.post(HAND, json={"product_id": black.id, "spools": 2}, headers=CSRF).json()

    item = _item(body)
    assert (item["reasons"][0]["by"], item["shopping_history"][0]["by"]) == ("frank", "frank")


def test_a_suggestion_a_viewer_token_makes_is_by_the_token(
    client: TestClient, black: Product
) -> None:
    agent = make_token(client, Role.VIEWER, name="Agent")

    response = client.post(
        f"{LIST}/suggestions",
        json={"product_id": black.id, "spools": 2},
        headers=bearer(agent["token"]),
    )

    assert response.status_code == 200, response.text
    [waiting] = response.json()["suggestions"]
    assert waiting["by"] == "Agent"
    # Its history shows once the product is on the list.
    body = client.post(HAND, json={"product_id": black.id, "spools": 1}, headers=admin()).json()
    suggested = _item(body)["shopping_history"][-1]
    assert (suggested["action"], suggested["by"]) == ("suggested", "Agent")


def test_adding_and_dismissing_suggestions_with_a_token_is_by_the_token(
    app: FastAPI, client: TestClient, ha: dict, black: Product
) -> None:
    viewer = signed_in(app, Role.VIEWER, username="vic")
    for _ in range(2):
        viewer.post(f"{LIST}/suggestions", json={"product_id": black.id, "spools": 1}, headers=CSRF)
    first, second = client.get(LIST, headers=admin()).json()["suggestions"]

    client.post(f"{LIST}/suggestions/{first['id']}/add", headers=bearer(ha["token"]))
    body = client.post(
        f"{LIST}/suggestions/{second['id']}/dismiss", headers=bearer(ha["token"])
    ).json()

    item = _item(body)
    assert item["reasons"][0]["by"] == "Kitchen HA"
    assert [(e["action"], e["by"]) for e in item["shopping_history"][:2]] == [
        ("suggestion_dismissed", "Kitchen HA"),
        ("suggestion_added", "Kitchen HA"),
    ]


def test_a_suggestion_a_token_made_before_tokens_were_recorded_is_by_a_token(
    client: TestClient, db: Session, black: Product
) -> None:
    db.add(Suggestion(product_id=black.id, spools=1))
    db.commit()

    [waiting] = client.get(LIST, headers=admin()).json()["suggestions"]

    assert waiting["by"] == "a token"
