"""On order on the product summary: the inventory list and the single product read it from the
product's shopping list item, 0 when it has none."""

from api_helpers import shown_inventory, shown_product
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session
from stock_helpers import set_on_order

from rollcall.db.models import Product


def _product(db: Session, name: str) -> Product:
    product = Product(
        filament_type="PLA", color_rgba="FFFFFFFF", display_name=name, provisional=True
    )
    db.add(product)
    db.commit()
    return product


def _on_order(client: TestClient) -> dict[str, int]:
    body = shown_inventory(client)
    return {item["product"]["display_name"]: item["on_order"] for item in body}


def _product_on_order(client: TestClient, product_id: int) -> int:
    return shown_product(client, product_id)["on_order"]


def test_the_inventory_list_gives_each_products_on_order_and_0_with_no_item(
    client: TestClient, db: Session
) -> None:
    black = _product(db, "Black")
    _product(db, "White")
    set_on_order(client, black.id, 2)

    assert _on_order(client) == {"Black": 2, "White": 0}


def test_the_single_product_read_gives_its_on_order_and_0_with_no_item(
    client: TestClient, db: Session
) -> None:
    black = _product(db, "Black")
    white = _product(db, "White")
    set_on_order(client, black.id, 3)

    assert _product_on_order(client, black.id) == 3
    assert _product_on_order(client, white.id) == 0


def test_changing_on_order_shows_on_the_next_read(client: TestClient, db: Session) -> None:
    black = _product(db, "Black")
    set_on_order(client, black.id, 2)

    set_on_order(client, black.id, 5)

    assert _on_order(client) == {"Black": 5}
    assert _product_on_order(client, black.id) == 5
