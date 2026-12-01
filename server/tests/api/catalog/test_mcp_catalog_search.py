"""catalog_search over MCP: the catalog read, keeping only the catalog colors that match the
text (ADR-0027)."""

import sys
from pathlib import Path

import pytest
from api_helpers import bearer
from fastapi.testclient import TestClient
from ofdb_fake import refresh
from test_owned_colors import by_hand

from rollcall.domain.enums import Role

sys.path.insert(0, str(Path(__file__).parent.parent / "mcp_server"))

from mcp_helpers import call_tool, machine_token  # noqa: E402

CATALOG = "/api/v1/catalog"


def _keeping(catalog: dict, names: list[str]) -> dict:
    """The catalog read with only the named catalog colors, and only the lines that have
    one."""
    lines = [
        {**line, "colors": [color for color in line["colors"] if color["name"] in names]}
        for line in catalog["lines"]
    ]
    return {**catalog, "lines": [line for line in lines if line["colors"]]}


@pytest.mark.parametrize("role", [Role.VIEWER, Role.EDITOR, Role.ADMIN])
@pytest.mark.parametrize(
    ("query", "names"),
    [
        ("white", ["Jade White"]),
        ("JADE white pla", ["Jade White"]),
        ("basic", ["Black", "Jade White", "Arctic Whisper"]),
        ("petg", ["Cream"]),
        ("10101", ["Black"]),
        ("9cdbd9", ["Arctic Whisper"]),
        ("white petg", []),
    ],
)
def test_catalog_search_gives_the_catalog_read_of_the_colors_matching_every_word(
    client: TestClient, role: Role, query: str, names: list[str]
) -> None:
    refresh(client)
    agent = machine_token(client, role)
    catalog = client.get(CATALOG, headers=bearer(agent)).json()

    found = call_tool(client, agent, "catalog_search", {"query": query})

    assert found == _keeping(catalog, names)
    assert [color["name"] for line in found["lines"] for color in line["colors"]] == names


def test_catalog_search_gives_ids_catalog_names_bambu_codes_and_whether_owned(
    client: TestClient,
) -> None:
    refresh(client)
    by_hand(client, "Black PLA", "050505FF", "var-black", "opened")

    found = call_tool(client, machine_token(client), "catalog_search", {"query": "pla basic"})

    [line] = found["lines"]
    assert [(c["uuid"], c["name"], c["bambu_code"], c["owned"]) for c in line["colors"]] == [
        ("var-black", "Black", "10101", True),
        ("var-jade", "Jade White", None, False),
        ("var-gradient", "Arctic Whisper", None, False),
    ]
