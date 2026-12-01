"""On order on the product summary: the inventory list and the single product read it from the
product's shopping list item, 0 when it has none."""

from api_helpers import CSRF, admin, scan, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from test_shopping_list_by_hand import _black
from test_shopping_list_on_order import on_order_path, ordered_path

from rollcall.db.models import Product
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role

INVENTORY = "/api/v1/inventory"


def _product(db: Session, name: str) -> Product:
    product = Product(
        filament_type="PLA", color_rgba="FFFFFFFF", display_name=name, provisional=True
    )
    db.add(product)
    db.commit()
    return product


def _on_order(client: TestClient) -> dict[str, int]:
    body = client.get(INVENTORY).json()
    return {item["product"]["display_name"]: item["on_order"] for item in body}


def _product_on_order(client: TestClient, product_id: int) -> int:
    return client.get(f"/api/v1/products/{product_id}").json()["on_order"]


def test_the_inventory_list_gives_each_products_on_order_and_0_with_no_item(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    editor = signed_in(app, Role.EDITOR)
    black = _black(db)
    _product(db, "White")
    editor.post(ordered_path(black.id), json={"spools": 2}, headers=CSRF)

    viewer = signed_in(app, Role.VIEWER)

    assert _on_order(viewer) == {"Black": 2, "White": 0}


def test_the_single_product_read_gives_its_on_order_and_0_with_no_item(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    editor = signed_in(app, Role.EDITOR)
    black = _black(db)
    white = _product(db, "White")
    editor.post(ordered_path(black.id), json={"spools": 3}, headers=CSRF)

    viewer = signed_in(app, Role.VIEWER)

    assert _product_on_order(viewer, black.id) == 3
    assert _product_on_order(viewer, white.id) == 0


def test_changing_on_order_shows_on_the_next_read(app: FastAPI, db: Session) -> None:
    editor = signed_in(app, Role.EDITOR)
    black = _black(db)
    editor.post(ordered_path(black.id), json={"spools": 2}, headers=CSRF)

    editor.put(on_order_path(black.id), json={"on_order": 5}, headers=CSRF)

    assert _on_order(editor) == {"Black": 5}
    assert _product_on_order(editor, black.id) == 5


def test_an_arrival_takes_one_off_on_the_next_read_and_its_undo_gives_it_back(
    app: FastAPI, client: TestClient, token: str, db: Session
) -> None:
    scan(client, token, SyntheticTag(), "received")
    [black] = db.query(Product).all()
    editor = signed_in(app, Role.EDITOR)
    editor.post(ordered_path(black.id), json={"spools": 2}, headers=CSRF)

    arrived = scan(client, token, SyntheticTag(), "received")
    assert _product_on_order(editor, black.id) == 1
    assert _on_order(editor) == {black.display_name: 1}

    client.post(f"/api/v1/events/{arrived['event_id']}/revert", headers=admin())
    assert _product_on_order(editor, black.id) == 2
