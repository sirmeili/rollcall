"""Security suite for /mcp (see docs/testing.md): only a machine token is accepted, and only
from stock_helpers import Roll
from TRUSTED_NETWORKS (ADR-0006, ADR-0027)."""

import pytest
from api_helpers import (
    CSRF,
    INTERNET_CLIENT,
    admin,
    bearer,
    browser,
    make_token,
    revoke_token,
    signed_in,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient
from mcp_helpers import machine_token, post_rpc, tool_names
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.auth import hash_token
from rollcall.db.models import MachineToken
from rollcall.domain.enums import Role


@pytest.mark.parametrize(
    "headers",
    [
        {},
        bearer("rcm_not-a-token-we-made"),
        bearer("ftm_not-a-token-we-made"),
        {"Authorization": "Basic dXNlcjpwYXNz"},
    ],
)
def test_no_token_or_an_unknown_one_is_401(client: TestClient, headers: dict) -> None:
    response = post_rpc(client, "tools/list", headers=headers)

    assert response.status_code == 401
    assert response.headers["WWW-Authenticate"] == "Bearer"


def test_a_machine_token_from_before_the_rename_is_accepted(
    client: TestClient, db: Session
) -> None:
    old_token = "ftm_" + "B" * 43  # noqa: S105 - test value
    db.add(MachineToken(name="Agent", role=Role.EDITOR, token_hash=hash_token(old_token)))
    db.commit()

    assert "stock_lookup" in tool_names(client, old_token)


def test_a_revoked_token_is_401_at_once(client: TestClient) -> None:
    agent = make_token(client, name="Agent")
    assert "stock_lookup" in tool_names(client, agent["token"])

    revoke_token(client, agent["id"])

    assert post_rpc(client, "tools/list", headers=bearer(agent["token"])).status_code == 401


def test_a_signed_in_session_is_not_accepted(app: FastAPI, client: TestClient) -> None:
    person = signed_in(app, Role.ADMIN)

    assert post_rpc(person, "tools/list", headers=CSRF).status_code == 401


def test_a_scanners_token_is_403(client: TestClient, token: str) -> None:
    response = post_rpc(client, "tools/list", headers=bearer(token))

    assert response.status_code == 403
    assert response.json() == {"detail": "only machine tokens can use this endpoint"}


def test_the_admin_token_is_403(client: TestClient) -> None:
    assert post_rpc(client, "tools/list", headers=admin()).status_code == 403


def test_a_machine_token_from_outside_trusted_networks_is_403(
    app: FastAPI, client: TestClient
) -> None:
    token = machine_token(client)
    away = browser(app, INTERNET_CLIENT)

    response = post_rpc(away, "tools/list", headers=bearer(token))

    assert response.status_code == 403
    assert response.headers["X-Rollcall-Refused"] == "local-network-only"


def test_a_call_updates_the_tokens_last_used(client: TestClient, db: Session) -> None:
    token = machine_token(client, name="Agent")

    tool_names(client, token)

    assert db.scalars(select(MachineToken)).one().last_used_at is not None
