"""MCP's check_request (#344): for each filament choice of a request, the grams wanted, held
and short, whether it is covered and, when short, its product's grams not yet held. Built from
the request read, over /mcp with a machine token."""

import sys
from pathlib import Path
from typing import Any

import pytest
from api_helpers import CSRF, admin, bearer, scan
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import BLACK, REQUESTS, person, stock, submitted

from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role

# The MCP tests' helpers: machine tokens and tool calls over HTTP.
sys.path.insert(0, str(Path(__file__).parent.parent / "mcp_server"))

from mcp_helpers import call_tool, machine_token, tool_error, tool_names  # noqa: E402

BLACK_PLA = "000000FF"


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


@pytest.fixture
def agent(client: TestClient) -> str:
    return machine_token(client, Role.EDITOR)


def _approved(
    sam: TestClient, frank: TestClient, choice: dict[str, Any], grams: int
) -> dict[str, Any]:
    """A request of sam's with one filament choice, approved with `grams`."""
    created = submitted(sam, choices=[choice])
    [shown] = created["choices"]
    response = frank.post(
        f"{REQUESTS}/{created['id']}/moves",
        json={
            "from_status": "submitted",
            "to_status": "approved",
            "note": "",
            "grams": {str(shown["id"]): grams},
        },
        headers=CSRF,
    )
    assert response.status_code == 200, response.text
    return response.json()


def _check(client: TestClient, agent: str, request_id: int) -> dict[str, Any]:
    return call_tool(client, agent, "check_request", {"request_id": request_id})


def _numbers(checked: dict[str, Any]) -> tuple[Any, ...]:
    [choice] = checked["choices"]
    return (
        choice["wanted_g"],
        choice["held_g"],
        choice["short_g"],
        choice["covered"],
        choice["available_g"],
    )


def test_a_covered_choice_holds_all_it_wants(
    client: TestClient, token: str, sam: TestClient, frank: TestClient, agent: str
) -> None:
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    read = _approved(sam, frank, {"product_id": pla}, 300)

    checked = _check(client, agent, read["id"])

    assert (checked["id"], checked["title"], checked["status"]) == (
        read["id"],
        "Lithophane lamp shade",
        "queued",
    )
    [choice] = checked["choices"]
    assert (choice["id"], choice["name"], choice["product_id"], choice["catalog_color"]) == (
        read["choices"][0]["id"],
        "PLA #000000",
        pla,
        None,
    )
    assert _numbers(checked) == (300, 300, 0, True, None)


def _spool(client: TestClient, product_id: int) -> int:
    [spool] = client.get(f"/api/v1/spools?product_id={product_id}", headers=admin()).json()["items"]
    return spool["id"]


def test_a_short_choice_gives_its_products_grams_not_yet_held(
    client: TestClient, token: str, sam: TestClient, frank: TestClient, agent: str
) -> None:
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    read = _approved(sam, frank, {"product_id": pla}, 300)
    [hold] = read["choices"][0]["holds"]
    # Holding less by hand leaves the Queued request short, with the rest of the spool free.
    lowered = frank.put(
        f"{REQUESTS}/{read['id']}/holds/{hold['id']}",
        json={"from_status": "queued", "spool_id": _spool(client, pla), "grams": 100},
        headers=CSRF,
    )
    assert lowered.status_code == 200, lowered.text

    checked = _check(client, agent, read["id"])

    assert checked["status"] == "queued"
    assert _numbers(checked) == (300, 100, 200, False, 900)
    [card] = [
        c
        for c in client.get("/api/v1/inventory", headers=bearer(agent)).json()
        if c["product"]["id"] == pla
    ]
    assert card["available_g"] == 900


def test_a_short_choice_with_no_stock_left_gives_0_grams_not_yet_held(
    client: TestClient, token: str, sam: TestClient, frank: TestClient, agent: str
) -> None:
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    read = _approved(sam, frank, {"product_id": pla}, 1500)

    checked = _check(client, agent, read["id"])

    assert checked["status"] == "waiting_on_filament"
    assert _numbers(checked) == (1500, 1000, 500, False, 0)


def test_a_catalog_color_choice_is_checked_on_the_product_linked_to_it(
    client: TestClient, token: str, sam: TestClient, frank: TestClient, agent: str
) -> None:
    # This tag's ID links to Black in the catalog.
    linked = scan(client, token, SyntheticTag(variant_id="A00-K0"), "received")["product"]["id"]
    read = _approved(sam, frank, {"catalog_color": BLACK}, 1200)

    checked = _check(client, agent, read["id"])

    [choice] = checked["choices"]
    assert (choice["name"], choice["product_id"], choice["catalog_color"]) == (
        read["choices"][0]["name"],
        None,
        BLACK,
    )
    assert _numbers(checked) == (1200, 1000, 200, False, 0)
    assert [h["product_id"] for h in read["choices"][0]["holds"]] == [linked]


def test_a_submitted_request_has_wanted_nothing_yet(
    client: TestClient, token: str, sam: TestClient, agent: str
) -> None:
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    created = submitted(sam, choices=[{"product_id": pla}])

    checked = _check(client, agent, created["id"])

    assert checked["status"] == "submitted"
    assert _numbers(checked) == (None, 0, None, None, None)


def test_a_request_that_is_not_there_is_refused_as_rest_refuses_it(
    client: TestClient, agent: str
) -> None:
    rest = client.get(f"{REQUESTS}/999", headers=bearer(agent))

    result = tool_error(client, agent, "check_request", {"request_id": 999})

    assert rest.status_code == 404
    assert result == rest.json()["detail"]


def test_a_viewer_token_is_not_offered_check_request_as_rest_refuses_it_the_request(
    client: TestClient, sam: TestClient
) -> None:
    viewer = machine_token(client, Role.VIEWER, name="Viewer agent")
    request_id = submitted(sam)["id"]

    assert client.get(f"{REQUESTS}/{request_id}", headers=bearer(viewer)).status_code == 403
    assert "check_request" not in tool_names(client, viewer)
    assert "check_request" in tool_names(client, machine_token(client, Role.EDITOR))
