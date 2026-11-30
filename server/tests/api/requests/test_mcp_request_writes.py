"""request_set_status and the hold tools over MCP: the request move and the three hold
changes, with REST's rules and refusals, each recorded under the token's name (ADR-0027,
ADR-0028)."""

import json
import sys
from pathlib import Path
from typing import Any

import pytest
from api_helpers import CSRF, bearer
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, person, put_in, stock, submitted

from rollcall.domain.enums import Role

sys.path.insert(0, str(Path(__file__).parent.parent / "mcp_server"))

from mcp_helpers import call_tool, machine_token, tool_error, tool_names  # noqa: E402

BLACK_PLA = "000000FF"
WRITES = ["request_set_status", "hold_add", "hold_set", "hold_release"]


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


@pytest.fixture
def pla(client: TestClient, token: str) -> int:
    """A product with one Sealed spool."""
    return stock(client, token, BLACK_PLA, "PLA", "received")


def _queued(sam: TestClient, frank: TestClient, product_id: int) -> dict[str, Any]:
    """A request of sam's for the product, approved by frank with 100 g; Queued."""
    created = submitted(sam, choices=[{"product_id": product_id, "note": ""}])
    [choice] = created["choices"]
    response = frank.post(
        f"{REQUESTS}/{created['id']}/moves",
        json={
            "from_status": "submitted",
            "to_status": "approved",
            "grams": {str(choice["id"]): 100},
        },
        headers=CSRF,
    )
    assert response.status_code == 200, response.text
    assert response.json()["status"] == "queued"
    return response.json()


def _read(client: TestClient, agent: str, request_id: int) -> dict[str, Any]:
    return client.get(f"{REQUESTS}/{request_id}", headers=bearer(agent)).json()


def _by(entry: dict[str, Any]) -> tuple[str, str | None, str | None]:
    return entry["kind"], entry["username"], entry["token_name"]


def _hold(read: dict[str, Any]) -> dict[str, Any]:
    [choice] = read["choices"]
    [hold] = choice["holds"]
    return hold


# --- Who is offered them ----------------------------------------------------------------------


@pytest.mark.parametrize("tool", WRITES)
def test_a_viewer_token_is_neither_offered_the_request_writes_nor_let_use_them(
    client: TestClient, sam: TestClient, tool: str
) -> None:
    created = submitted(sam)
    viewer = machine_token(client, Role.VIEWER)
    refused = client.post(
        f"{REQUESTS}/{created['id']}/moves",
        json={"from_status": "submitted", "to_status": "cancelled", "note": "x"},
        headers=bearer(viewer),
    )
    arguments = {
        "request_id": created["id"],
        "from_status": "submitted",
        "to_status": "cancelled",
        "choice_id": 1,
        "hold_id": 1,
        "spool_id": 1,
        "grams": 1,
    }
    if tool != "request_set_status":
        arguments.pop("to_status")

    assert tool not in tool_names(client, viewer)
    assert refused.status_code == 403
    assert tool_error(client, viewer, tool, arguments) == "requires the editor role"


@pytest.mark.parametrize("role", [Role.EDITOR, Role.ADMIN])
def test_editor_and_admin_tokens_are_offered_the_request_writes(
    client: TestClient, role: Role
) -> None:
    names = tool_names(client, machine_token(client, role))

    assert all(tool in names for tool in WRITES)


# --- request_set_status ----------------------------------------------------------------------


def test_request_set_status_makes_the_move_under_the_tokens_name(
    client: TestClient, sam: TestClient, frank: TestClient, pla: int
) -> None:
    queued = _queued(sam, frank, pla)
    agent = machine_token(client, Role.EDITOR, name="Claude Code")

    found = call_tool(
        client,
        agent,
        "request_set_status",
        {
            "request_id": queued["id"],
            "from_status": "queued",
            "to_status": "printing",
            "note": "On the A1.",
        },
    )

    assert found == _read(client, agent, queued["id"])
    entry = found["history"][0]
    assert (*_by(entry), entry["to_value"], entry["note"]) == (
        "status_changed",
        None,
        "Claude Code",
        "printing",
        "On the A1.",
    )


def test_request_set_status_approves_with_grams_for_an_admin_token(
    client: TestClient, sam: TestClient, pla: int
) -> None:
    created = submitted(sam, choices=[{"product_id": pla, "note": ""}])
    [choice] = created["choices"]
    agent = machine_token(client, Role.ADMIN, name="Claude Code")

    found = call_tool(
        client,
        agent,
        "request_set_status",
        {
            "request_id": created["id"],
            "from_status": "submitted",
            "to_status": "approved",
            "grams": {str(choice["id"]): 100},
        },
    )

    assert found == _read(client, agent, created["id"])
    assert found["status"] == "queued"
    assert _hold(found)["grams"] == 100
    approved = found["history"][1]
    assert (*_by(approved), approved["to_value"]) == (
        "status_changed",
        None,
        "Claude Code",
        "approved",
    )


def test_a_move_the_token_may_not_make_is_a_tool_error_with_rests_message(
    client: TestClient, sam: TestClient
) -> None:
    created = submitted(sam)
    agent = machine_token(client, Role.EDITOR)
    body = {"from_status": "submitted", "to_status": "rejected", "note": "Too big."}
    refused = client.post(f"{REQUESTS}/{created['id']}/moves", json=body, headers=bearer(agent))

    result = tool_error(client, agent, "request_set_status", {"request_id": created["id"], **body})

    assert refused.status_code == 403
    assert result == refused.json()["detail"]
    assert _read(client, agent, created["id"])["status"] == "submitted"


def test_a_move_missing_its_reason_is_a_tool_error_with_rests_problem(
    client: TestClient, sam: TestClient
) -> None:
    created = submitted(sam)
    agent = machine_token(client, Role.ADMIN)
    body = {"from_status": "submitted", "to_status": "rejected", "note": "  "}
    refused = client.post(f"{REQUESTS}/{created['id']}/moves", json=body, headers=bearer(agent))

    result = tool_error(client, agent, "request_set_status", {"request_id": created["id"], **body})

    assert refused.status_code == 422
    assert json.loads(result) == refused.json()["detail"]
    assert _read(client, agent, created["id"])["status"] == "submitted"


def test_a_move_from_a_status_the_request_has_left_is_a_tool_error_with_rests_message(
    client: TestClient, sam: TestClient
) -> None:
    created = submitted(sam)
    agent = machine_token(client, Role.ADMIN)
    body = {"from_status": "approved", "to_status": "queued"}
    refused = client.post(f"{REQUESTS}/{created['id']}/moves", json=body, headers=bearer(agent))

    result = tool_error(client, agent, "request_set_status", {"request_id": created["id"], **body})

    assert refused.status_code == 409
    assert result == refused.json()["detail"]


# --- The hold tools ---------------------------------------------------------------------------


def test_hold_add_holds_grams_of_a_spool_under_the_tokens_name(
    client: TestClient, token: str, sam: TestClient, frank: TestClient, pla: int
) -> None:
    queued = _queued(sam, frank, pla)
    [choice] = queued["choices"]
    spool_id = _hold(queued)["spool_id"]
    agent = machine_token(client, Role.EDITOR, name="Claude Code")

    found = call_tool(
        client,
        agent,
        "hold_add",
        {
            "request_id": queued["id"],
            "choice_id": choice["id"],
            "from_status": "queued",
            "spool_id": spool_id,
            "grams": 50,
        },
    )

    assert found == _read(client, agent, queued["id"])
    # Held on the same spool, so its 100 g and the 50 g are one hold.
    assert _hold(found)["grams"] == 150
    assert _by(found["history"][0]) == ("holds_changed", None, "Claude Code")


def test_hold_set_changes_a_holds_grams_under_the_tokens_name(
    client: TestClient, sam: TestClient, frank: TestClient, pla: int
) -> None:
    queued = _queued(sam, frank, pla)
    hold = _hold(queued)
    agent = machine_token(client, Role.EDITOR, name="Claude Code")

    found = call_tool(
        client,
        agent,
        "hold_set",
        {
            "request_id": queued["id"],
            "hold_id": hold["id"],
            "from_status": "queued",
            "spool_id": hold["spool_id"],
            "grams": 60,
        },
    )

    assert found == _read(client, agent, queued["id"])
    assert _hold(found)["grams"] == 60
    assert _by(found["history"][0]) == ("holds_changed", None, "Claude Code")


def test_hold_release_releases_a_hold_under_the_tokens_name(
    client: TestClient, sam: TestClient, frank: TestClient, pla: int
) -> None:
    queued = _queued(sam, frank, pla)
    hold = _hold(queued)
    agent = machine_token(client, Role.ADMIN, name="Claude Code")

    found = call_tool(
        client,
        agent,
        "hold_release",
        {"request_id": queued["id"], "hold_id": hold["id"], "from_status": "queued"},
    )

    assert found == _read(client, agent, queued["id"])
    [choice] = found["choices"]
    assert choice["holds"] == []
    assert _by(found["history"][0]) == ("holds_changed", None, "Claude Code")


def test_holding_more_than_a_spool_has_is_a_tool_error_with_rests_problem(
    client: TestClient, sam: TestClient, frank: TestClient, pla: int
) -> None:
    queued = _queued(sam, frank, pla)
    [choice] = queued["choices"]
    agent = machine_token(client, Role.EDITOR)
    body = {"from_status": "queued", "spool_id": _hold(queued)["spool_id"], "grams": 5000}
    refused = client.post(
        f"{REQUESTS}/{queued['id']}/choices/{choice['id']}/holds", json=body, headers=bearer(agent)
    )

    result = tool_error(
        client,
        agent,
        "hold_add",
        {"request_id": queued["id"], "choice_id": choice["id"], **body},
    )

    assert refused.status_code == 422
    assert json.loads(result) == refused.json()["detail"]


def test_an_editor_tokens_hold_change_on_an_approved_request_is_a_tool_error_with_rests_message(
    client: TestClient, sam: TestClient, frank: TestClient, pla: int
) -> None:
    queued = _queued(sam, frank, pla)
    hold = _hold(queued)
    put_in(frank, queued["id"], "approved")
    agent = machine_token(client, Role.EDITOR)
    refused = client.delete(
        f"{REQUESTS}/{queued['id']}/holds/{hold['id']}?from_status=approved",
        headers=bearer(agent),
    )

    result = tool_error(
        client,
        agent,
        "hold_release",
        {"request_id": queued["id"], "hold_id": hold["id"], "from_status": "approved"},
    )

    assert refused.status_code == 403
    assert result == refused.json()["detail"]
