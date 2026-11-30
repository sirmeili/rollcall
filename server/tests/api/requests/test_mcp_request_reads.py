"""request_list and request_get over MCP: the request list read, with its filters and order,
and the request read, with its filament choices and holds (ADR-0027)."""

import json
import sys
from pathlib import Path
from typing import Any

import pytest
from api_helpers import CSRF, bearer
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, move, person, stock, submitted

from rollcall.domain.enums import Role

sys.path.insert(0, str(Path(__file__).parent.parent / "mcp_server"))

from mcp_helpers import call_tool, machine_token, tool_error, tool_names  # noqa: E402

BLACK_PLA = "000000FF"


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


def _held(sam: TestClient, frank: TestClient, product_id: int) -> dict[str, Any]:
    """A request of sam's for the product, approved by frank with 100 g, which Approve holds
    of a spool of it."""
    created = submitted(sam, title="Held", choices=[{"product_id": product_id, "note": ""}])
    [choice] = created["choices"]
    response = frank.post(
        f"{REQUESTS}/{created['id']}/moves",
        json={
            "from_status": "submitted",
            "to_status": "approved",
            "note": "",
            "grams": {str(choice["id"]): 100},
        },
        headers=CSRF,
    )
    assert response.status_code == 200, response.text
    return response.json()


@pytest.fixture
def requests(client: TestClient, token: str, sam: TestClient, frank: TestClient) -> dict[str, int]:
    """sam's requests: one held, one Submitted, one urgent, and one cancelled."""
    product_id = stock(client, token, BLACK_PLA, "PLA", "received")
    held = _held(sam, frank, product_id)
    plain = submitted(sam, title="Plain")
    urgent = submitted(sam, title="Urgent", priority="urgent")
    cancelled = submitted(sam, title="Cancelled")
    assert move(sam, cancelled["id"], "submitted", "cancelled").status_code == 200
    return {
        "held": held["id"],
        "plain": plain["id"],
        "urgent": urgent["id"],
        "cancelled": cancelled["id"],
    }


@pytest.mark.parametrize("tool", ["request_list", "request_get"])
def test_a_viewer_token_is_neither_offered_the_request_reads_nor_let_use_them(
    client: TestClient, tool: str
) -> None:
    viewer = machine_token(client, Role.VIEWER)

    assert tool not in tool_names(client, viewer)
    assert client.get(REQUESTS, headers=bearer(viewer)).status_code == 403
    assert tool_error(client, viewer, tool, {"request_id": 1}) == "requires the editor role"


@pytest.mark.parametrize("role", [Role.EDITOR, Role.ADMIN])
@pytest.mark.parametrize(
    ("filters", "query", "titles"),
    [
        ({}, "", ["Urgent", "Held", "Plain"]),
        ({"tab": "active"}, "?tab=active", ["Urgent", "Held", "Plain"]),
        ({"tab": "closed"}, "?tab=closed", ["Cancelled"]),
        ({"status": ["submitted"]}, "?status=submitted", ["Urgent", "Plain"]),
        (
            {"status": ["submitted", "queued"]},
            "?status=submitted&status=queued",
            ["Urgent", "Held", "Plain"],
        ),
        ({"mine": True}, "?mine=true", []),
    ],
)
@pytest.mark.usefixtures("requests")
def test_request_list_gives_the_request_list_read_with_its_filters_and_order(
    client: TestClient, role: Role, filters: dict, query: str, titles: list[str]
) -> None:
    agent = machine_token(client, role)
    listed = client.get(f"{REQUESTS}{query}", headers=bearer(agent)).json()

    found = call_tool(client, agent, "request_list", filters)

    assert found == listed
    assert [row["title"] for row in found] == titles


@pytest.mark.usefixtures("requests")
def test_a_closed_status_filter_is_a_tool_error_with_rests_problem(client: TestClient) -> None:
    agent = machine_token(client, Role.EDITOR)
    refused = client.get(f"{REQUESTS}?status=cancelled", headers=bearer(agent))

    result = tool_error(client, agent, "request_list", {"status": ["cancelled"]})

    assert refused.status_code == 422
    assert json.loads(result) == refused.json()["detail"]


@pytest.mark.parametrize("role", [Role.EDITOR, Role.ADMIN])
@pytest.mark.parametrize("which", ["held", "plain", "cancelled"])
def test_request_get_gives_the_request_read(
    client: TestClient, requests: dict[str, int], role: Role, which: str
) -> None:
    agent = machine_token(client, role)
    read = client.get(f"{REQUESTS}/{requests[which]}", headers=bearer(agent)).json()

    found = call_tool(client, agent, "request_get", {"request_id": requests[which]})

    assert found == read


def test_request_get_gives_the_filament_choices_and_their_holds(
    client: TestClient, requests: dict[str, int]
) -> None:
    agent = machine_token(client, Role.EDITOR)

    found = call_tool(client, agent, "request_get", {"request_id": requests["held"]})

    [choice] = found["choices"]
    [hold] = choice["holds"]
    assert hold["grams"] == 100


@pytest.mark.usefixtures("requests")
def test_a_request_that_isnt_there_is_refused_as_rest_refuses_it(client: TestClient) -> None:
    agent = machine_token(client, Role.EDITOR)
    refused = client.get(f"{REQUESTS}/9999", headers=bearer(agent))

    result = tool_error(client, agent, "request_get", {"request_id": 9999})

    assert refused.status_code == 404
    assert result == refused.json()["detail"]
