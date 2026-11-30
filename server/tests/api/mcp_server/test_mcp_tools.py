"""The MCP server at /mcp: a machine token sees the tools its role may use over REST, and
each tool gives the same JSON as the REST read it wraps (ADR-0027)."""

import json

import pytest
from api_helpers import bearer, scan
from fastapi import HTTPException, status
from fastapi.testclient import TestClient
from mcp_helpers import call_tool, machine_token, tool_error, tool_names
from pydantic import BaseModel
from sqlalchemy.orm import Session

from rollcall.db.models import Product
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role
from rollcall.mcp_server import tools
from rollcall.mcp_server.tool import Tool, ToolCall

WHITE_PLA = {"color_rgba": "FFFFFFFF"}
RED_PETG = {
    "material_id": "GFG00",
    "filament_type": "PETG",
    "detailed_filament_type": "PETG Basic",
    "color_rgba": "FF0000FF",
}
# The tools a Viewer token is offered, and those an Editor and Admin token are, in order.
VIEWER_TOOLS = ["stock_lookup", "catalog_search", "shopping_list"]
EDITOR_TOOLS = ["stock_lookup", "catalog_search", "request_list", "request_get", "shopping_list"]


def _stock(client: TestClient, scanner: str, db: Session) -> None:
    """Black PLA: 1 sealed, 1 open. Jade White PLA: 1 sealed. Red PETG: 1 empty."""
    black = [SyntheticTag(), SyntheticTag()]
    white = SyntheticTag(**WHITE_PLA)
    red = SyntheticTag(**RED_PETG)
    for tag in [*black, white, red]:
        scan(client, scanner, tag, "received")
    scan(client, scanner, black[1], "opened")
    scan(client, scanner, red, "opened")
    scan(client, scanner, red, "empty")
    # As a product linked to the catalog is named.
    white_product = db.query(Product).filter(Product.color_rgba == "FFFFFFFF").one()
    white_product.display_name = "Jade White PLA Basic"
    db.commit()


@pytest.mark.parametrize(
    ("role", "names"),
    [(Role.VIEWER, VIEWER_TOOLS), (Role.EDITOR, EDITOR_TOOLS), (Role.ADMIN, EDITOR_TOOLS)],
)
def test_each_role_is_offered_the_tools_its_routes_allow(
    client: TestClient, role: Role, names: list[str]
) -> None:
    assert tool_names(client, machine_token(client, role)) == names


@pytest.mark.parametrize(
    ("query", "names"),
    [
        ("white", ["Jade White PLA Basic"]),
        ("JADE white pla", ["Jade White PLA Basic"]),
        ("pla", ["Jade White PLA Basic", "PLA Basic #000000"]),
        ("petg", ["PETG Basic #FF0000"]),
        ("ff0000", ["PETG Basic #FF0000"]),
        ("white petg", []),
    ],
)
def test_stock_lookup_gives_the_inventory_read_of_the_products_matching_every_word(
    client: TestClient, token: str, db: Session, query: str, names: list[str]
) -> None:
    _stock(client, token, db)
    agent = machine_token(client)
    inventory = client.get("/api/v1/inventory", headers=bearer(agent)).json()

    found = call_tool(client, agent, "stock_lookup", {"query": query})

    assert found == [card for card in inventory if card["product"]["display_name"] in names]
    assert [card["product"]["display_name"] for card in found] == names


def test_stock_lookup_gives_ids_spool_counts_and_available_grams(
    client: TestClient, token: str, db: Session
) -> None:
    _stock(client, token, db)

    [black] = call_tool(client, machine_token(client), "stock_lookup", {"query": "000000"})

    assert isinstance(black["product"]["id"], int)
    assert black["counts"] == {"sealed": 1, "open": 1, "empty": 0, "unknown": 0}
    assert black["available_g"] == 2000  # a full 1 kg sealed spool and a full 1 kg open one


# --- Listed by role, refusals as tool errors ---------------------------------------------


class _Nothing(BaseModel):
    pass


def _refuse(call: ToolCall, arguments: _Nothing) -> None:
    raise HTTPException(status.HTTP_404_NOT_FOUND, "no such request")


# A tool for Editors and up, whose route refuses everything with 404.
EDITOR_TOOL = Tool(
    name="editor_tool",
    description="For Editors",
    role=Role.EDITOR,
    arguments=_Nothing,
    result=None,
    run=_refuse,
)


@pytest.fixture
def with_editor_tool(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(tools, "TOOLS", [*tools.TOOLS, EDITOR_TOOL])


@pytest.mark.usefixtures("with_editor_tool")
@pytest.mark.parametrize(
    ("role", "names"),
    [
        (Role.VIEWER, VIEWER_TOOLS),
        (Role.EDITOR, [*EDITOR_TOOLS, "editor_tool"]),
        (Role.ADMIN, [*EDITOR_TOOLS, "editor_tool"]),
    ],
)
def test_a_token_is_offered_only_the_tools_its_role_allows(
    client: TestClient, role: Role, names: list[str]
) -> None:
    assert tool_names(client, machine_token(client, role)) == names


@pytest.mark.usefixtures("with_editor_tool")
def test_a_tool_above_the_tokens_role_is_refused_as_rest_refuses_it(client: TestClient) -> None:
    result = tool_error(client, machine_token(client, Role.VIEWER), "editor_tool", {})

    assert result == "requires the editor role"


@pytest.mark.usefixtures("with_editor_tool")
def test_a_refusal_from_the_route_is_a_tool_error_with_its_message(client: TestClient) -> None:
    result = tool_error(client, machine_token(client, Role.EDITOR), "editor_tool", {})

    assert result == "no such request"


def test_an_unknown_tool_is_a_tool_error(client: TestClient) -> None:
    result = tool_error(client, machine_token(client), "drop_tables", {})

    assert result == "no tool named drop_tables"


@pytest.mark.parametrize("arguments", [{}, {"query": ""}, {"query": "rcm_secret" * 20}])
def test_bad_arguments_are_a_tool_error_that_never_repeats_them(
    client: TestClient, arguments: dict
) -> None:
    result = tool_error(client, machine_token(client), "stock_lookup", arguments)

    [problem] = json.loads(result)
    assert problem["loc"] == ["query"]
    assert "rcm_secret" not in result
