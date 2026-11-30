"""printer_status (#345): the printer status read over MCP, the same JSON as REST gives."""

import pytest
from api_helpers import bearer
from fastapi import FastAPI
from fastapi.testclient import TestClient
from mcp_helpers import call_tool, machine_token, tool_error, tool_names
from printer_status_helpers import add_printers
from sqlalchemy.orm import Session

from rollcall.domain.enums import Role


@pytest.mark.parametrize("role", [Role.EDITOR, Role.ADMIN])
def test_printer_status_gives_what_the_rest_read_gives(
    app: FastAPI, client: TestClient, db: Session, role: Role
) -> None:
    add_printers(app, db)
    agent = machine_token(client, role)
    rest = client.get("/api/v1/printers/status", headers=bearer(agent)).json()

    found = call_tool(client, agent, "printer_status", {})

    assert found == rest
    a1, p1s = found
    assert a1["current_job"] is None  # a printer with no job
    assert p1s["current_job"]["name"] == "Cable clip"  # a printer with a job
    assert p1s["slots"][1]["spool"] is None  # and an empty slot


def test_a_viewer_token_is_not_offered_printer_status(client: TestClient) -> None:
    assert "printer_status" not in tool_names(client, machine_token(client, Role.VIEWER))


def test_a_viewer_token_is_refused_printer_status_as_rest_refuses_it(client: TestClient) -> None:
    agent = machine_token(client, Role.VIEWER)

    result = tool_error(client, agent, "printer_status", {})

    assert client.get("/api/v1/printers/status", headers=bearer(agent)).status_code == 403
    assert result == "requires the editor role"
