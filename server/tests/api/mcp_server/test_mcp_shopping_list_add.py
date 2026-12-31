"""shopping_list_add (#346): the hand-reason add over MCP, made by the token, with REST's
refusals as tool errors."""

import json

import pytest
from api_helpers import shown_shopping_list
from fastapi.testclient import TestClient
from mcp_helpers import call_tool, machine_token, tool_error, tool_names
from sqlalchemy.orm import Session
from test_shopping_list import JADE, _jade_white_in_the_catalog

from rollcall.db.models import Product
from rollcall.domain.enums import Role


@pytest.fixture
def black(db: Session) -> Product:
    product = Product(filament_type="PLA", color_rgba="000000FF", display_name="Black PLA Basic")
    db.add(product)
    db.commit()
    return product


def _items(body: dict) -> list[dict]:
    return [i for line in body["lines"] for i in line["items"]] + body["not_in_catalog"]


@pytest.mark.parametrize("role", [Role.EDITOR, Role.ADMIN])
def test_adding_a_product_puts_it_on_the_list_by_the_token(
    client: TestClient, black: Product, role: Role
) -> None:
    agent = machine_token(client, role, name="Claude Code")

    found = call_tool(client, agent, "shopping_list_add", {"product_id": black.id, "spools": 2})

    assert found == shown_shopping_list(client)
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
# What REST answers is in `server-rs/tests/shopping_list.rs`.

NOT_ONE = "Value error, give a product_id or a catalog_color, not both"


@pytest.mark.parametrize(
    ("arguments", "refusal"),
    [
        ({"spools": 1}, ([], NOT_ONE)),
        ({"product_id": 1, "catalog_color": JADE, "spools": 1}, ([], NOT_ONE)),
        (
            {"product_id": 1, "spools": 0},
            (["spools"], "Input should be greater than or equal to 1"),
        ),
        (
            {"product_id": 1, "spools": 1000},
            (["spools"], "Input should be less than or equal to 999"),
        ),
        (
            {"product_id": "Black PLA Basic", "spools": 1},
            (
                ["product_id"],
                "Input should be a valid integer, unable to parse string as an integer",
            ),
        ),
    ],
)
def test_bad_arguments_are_a_tool_error_with_rests_problems(
    client: TestClient, black: Product, arguments: dict, refusal: tuple[list[str], str]
) -> None:
    agent = machine_token(client, Role.EDITOR)

    problems = json.loads(tool_error(client, agent, "shopping_list_add", arguments))

    assert [(p["loc"], p["msg"]) for p in problems] == [refusal]
    assert _items(shown_shopping_list(client)) == []


def test_an_unknown_catalog_color_is_a_tool_error_with_rests_problem(client: TestClient) -> None:
    agent = machine_token(client, Role.EDITOR)
    arguments = {"catalog_color": "no-such-color", "spools": 1}

    result = json.loads(tool_error(client, agent, "shopping_list_add", arguments))

    assert result == {"problems": {"catalog_color": "No such catalog color."}}


def test_a_missing_product_is_a_tool_error_with_rests_message(client: TestClient) -> None:
    agent = machine_token(client, Role.EDITOR)
    arguments = {"product_id": 999, "spools": 1}

    result = tool_error(client, agent, "shopping_list_add", arguments)

    assert result == "no such product"


def test_a_viewer_token_is_not_offered_shopping_list_add(client: TestClient) -> None:
    assert "shopping_list_add" not in tool_names(client, machine_token(client, Role.VIEWER))


def test_a_viewer_token_is_refused_shopping_list_add_as_rest_refuses_it(
    client: TestClient, black: Product
) -> None:
    agent = machine_token(client, Role.VIEWER)
    arguments = {"product_id": black.id, "spools": 1}

    result = tool_error(client, agent, "shopping_list_add", arguments)

    assert result == "requires the editor role"
    assert _items(shown_shopping_list(client)) == []
