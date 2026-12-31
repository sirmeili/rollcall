"""shopping_list over MCP: the shopping list read, with each item's reasons and on order
(ADR-0027)."""

import sys
from pathlib import Path

import pytest
from api_helpers import CSRF, shown_shopping_list, signed_in
from fastapi import FastAPI
from fastapi.testclient import TestClient
from mcp_helpers import call_tool, machine_token
from sqlalchemy import select
from stock_helpers import saved, set_on_order

from rollcall.db.models import Product, User
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role
from rollcall.services.shopping_list import add_by_hand

# The print request tests' helpers: Requesters, stock on the shelf, and request bodies.
sys.path.insert(0, str(Path(__file__).parent.parent / "requests"))

from front_door import serve_requests  # noqa: E402
from request_helpers import REQUESTS, person, stock, submitted  # noqa: E402


@pytest.fixture
def shopping(app: FastAPI, client: TestClient, token: str) -> None:
    """One sealed 1 kg spool of Black PLA, which sam's approved request for 1500 g is short
    of; and 2 spools of White PLA added by hand by frank, 1 of them on order."""
    serve_requests(app)
    black = stock(client, token, "000000FF", "PLA", "received")
    white = stock(client, token, "FFFFFFFF", "PLA", "received")
    sam = person(app, "sam")
    frank = signed_in(app, Role.ADMIN, username="frank")
    created = submitted(sam, choices=[{"product_id": black, "note": ""}])
    [choice] = created["choices"]
    approved = frank.post(
        f"{REQUESTS}/{created['id']}/moves",
        json={
            "from_status": "submitted",
            "to_status": "approved",
            "note": "",
            "grams": {str(choice["id"]): 1500},
        },
        headers=CSRF,
    )
    assert approved.status_code == 200, approved.text
    with saved(client) as session:
        by = session.scalars(select(User).where(User.username == "frank")).one()
        add_by_hand(session, session.get_one(Product, white), 2, by.id, utcnow())
    set_on_order(client, white, 1)


@pytest.mark.usefixtures("shopping")
@pytest.mark.parametrize("role", [Role.VIEWER, Role.EDITOR, Role.ADMIN])
def test_shopping_list_gives_the_shopping_list_read(client: TestClient, role: Role) -> None:
    read = shown_shopping_list(client)  # as an Admin sees it
    if role is Role.VIEWER:
        [reason] = [r for i in read["not_in_catalog"] for r in i["reasons"] if "short_g" in r]
        reason["request_id"] = reason["title"] = None

    found = call_tool(client, machine_token(client, role), "shopping_list", {})

    assert found == read


@pytest.mark.usefixtures("shopping")
def test_shopping_list_gives_each_items_reasons_and_on_order(client: TestClient) -> None:
    found = call_tool(client, machine_token(client), "shopping_list", {})

    items = {
        item["product"]["display_name"]: item for line in found["lines"] for item in line["items"]
    } | {item["product"]["display_name"]: item for item in found["not_in_catalog"]}
    assert sorted(items) == ["PLA #000000", "PLA #FFFFFF"]
    assert [reason["kind"] for reason in items["PLA #000000"]["reasons"]] == ["request"]
    assert [reason["kind"] for reason in items["PLA #FFFFFF"]["reasons"]] == ["hand"]
    assert items["PLA #FFFFFF"]["on_order"] == 1
