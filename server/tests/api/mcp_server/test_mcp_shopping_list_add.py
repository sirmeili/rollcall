"""shopping_list_add (#346): the hand-reason add over MCP, made by the token, with REST's
refusals as tool errors."""

import json

import pytest
from api_helpers import admin, bearer
from fastapi.testclient import TestClient
from httpx import Response
from mcp_helpers import call_tool, machine_token, tool_error, tool_names
from sqlalchemy.orm import Session
from test_shopping_list import JADE, _jade_white_in_the_catalog

from rollcall.db.models import Product
from rollcall.domain.enums import Role

LIST = "/api/v1/shopping-list"


@pytest.fixture
def black(db: Session) -> Product:
    product = Product(filament_type="PLA", color_rgba="000000FF", display_name="Black PLA Basic")
    db.add(product)
    db.commit()
    return product


def _items(body: dict) -> list[dict]:
    return [i for line in body["lines"] for i in line["items"]] + body["not_in_catalog"]


def _rest(client: TestClient, token: str, body: dict) -> Response:
    return client.post(f"{LIST}/hand-reasons", json=body, headers=bearer(token))


@pytest.mark.parametrize("role", [Role.EDITOR, Role.ADMIN])
def test_adding_a_product_puts_it_on_the_list_by_the_token(
    client: TestClient, black: Product, role: Role
) -> None:
    agent = machine_token(client, role, name="Claude Code")

    found = call_tool(client, agent, "shopping_list_add", {"product_id": black.id, "spools": 2})

    assert found == client.get(LIST, headers=admin()).json()
    [item] = _items(found)
    assert (item["product"]["id"], item["to_buy"]) == (black.id, 2)
    [reason] = item["reasons"]
    assert (reason["kind"], reason["spools"], reason["by"]) == ("hand", 2, "Claude Code")
    [entry] = item["shopping_history"]
    assert (entry["action"], entry["spools"], entry["by"]) == ("added_by_hand", 2, "Claude Code")


def test_a_catalog_color_with_no_product_gets_a_provisional_one_linked_by_the_token(
    client: TestClient, db: Session
) -> None:
    _jade_white_in_the_catalog(db)
    agent = machine_token(client, Role.EDITOR, name="Claude Code")

    found = call_tool(client, agent, "shopping_list_add", {"catalog_color": JADE, "spools": 1})

    [item] = _items(found)
    made = item["product"]
    assert made["display_name"] == "Jade White PLA Basic"
    assert (made["provisional"], made["from_catalog"]) == (True, True)
    link = made["catalog_link"]
    assert (link["uuid"], link["how"], link["linked_by"]) == (JADE, "hand", "Claude Code")
    assert (item["to_buy"], item["reasons"][0]["by"]) == (1, "Claude Code")


# --- Refusals: the message REST answers with, as a tool error ----------------------------


@pytest.mark.parametrize(
    "arguments",
    [
        {"spools": 1},
        {"product_id": 1, "catalog_color": JADE, "spools": 1},
        {"product_id": 1, "spools": 0},
        {"product_id": 1, "spools": 1000},
        {"product_id": "Black PLA Basic", "spools": 1},
    ],
)
def test_bad_arguments_are_a_tool_error_with_rests_problems(
    client: TestClient, black: Product, arguments: dict
) -> None:
    agent = machine_token(client, Role.EDITOR)
    rest = _rest(client, agent, arguments)

    problems = json.loads(tool_error(client, agent, "shopping_list_add", arguments))

    assert rest.status_code == 422
    assert [(p["loc"], p["msg"]) for p in problems] == [
        (p["loc"][1:], p["msg"])  # REST's start at "body"
        for p in rest.json()["detail"]
    ]
    assert _items(client.get(LIST, headers=admin()).json()) == []


def test_an_unknown_catalog_color_is_a_tool_error_with_rests_problem(client: TestClient) -> None:
    agent = machine_token(client, Role.EDITOR)
    arguments = {"catalog_color": "no-such-color", "spools": 1}
    rest = _rest(client, agent, arguments)

    result = json.loads(tool_error(client, agent, "shopping_list_add", arguments))

    assert rest.status_code == 422
    assert result == rest.json()["detail"]
    assert result == {"problems": {"catalog_color": "No such catalog color."}}


def test_a_missing_product_is_a_tool_error_with_rests_message(client: TestClient) -> None:
    agent = machine_token(client, Role.EDITOR)
    arguments = {"product_id": 999, "spools": 1}
    rest = _rest(client, agent, arguments)

    result = tool_error(client, agent, "shopping_list_add", arguments)

    assert rest.status_code == 404
    assert result == rest.json()["detail"] == "no such product"


def test_a_viewer_token_is_not_offered_shopping_list_add(client: TestClient) -> None:
    assert "shopping_list_add" not in tool_names(client, machine_token(client, Role.VIEWER))


def test_a_viewer_token_is_refused_shopping_list_add_as_rest_refuses_it(
    client: TestClient, black: Product
) -> None:
    agent = machine_token(client, Role.VIEWER)
    arguments = {"product_id": black.id, "spools": 1}
    rest = _rest(client, agent, arguments)

    result = tool_error(client, agent, "shopping_list_add", arguments)

    assert rest.status_code == 403
    assert result == rest.json()["detail"] == "requires the editor role"
    assert _items(client.get(LIST, headers=admin()).json()) == []
