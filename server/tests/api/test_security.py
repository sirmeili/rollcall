"""Security suite (see docs/testing.md): unauthenticated access refused,
scopes enforced, oversized payloads rejected."""

import json
from collections.abc import Iterator

import pytest
from api_helpers import BASE_URL, LAN_CLIENT, admin, bearer, make_token, revoke_device
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session

from rollcall.auth import hash_token
from rollcall.config import Settings
from rollcall.db.models import Device
from rollcall.main import create_app

# The MCP endpoint is the Python server's only route now; the others are the Rust front door's.
PROTECTED = [("get", "/mcp"), ("post", "/mcp"), ("delete", "/mcp")]
# Only a machine token may use it (ADR-0027).
ADMIN_ONLY = PROTECTED


def _call(client: TestClient, method: str, path: str, headers: dict[str, str] | None = None):  # noqa: ANN202
    if method in ("post", "patch"):
        return client.request(method.upper(), path, json={}, headers=headers)
    return client.request(method.upper(), path, headers=headers)


@pytest.mark.parametrize(("method", "path"), PROTECTED)
def test_every_route_except_health_needs_a_token(
    client: TestClient, method: str, path: str
) -> None:
    response = _call(client, method, path)

    assert response.status_code == 401
    assert response.headers["www-authenticate"] == "Bearer"


@pytest.mark.parametrize(("method", "path"), PROTECTED)
@pytest.mark.parametrize(
    "header",
    ["Bearer wrong-token", "Bearer rcd_not-a-real-token", "Basic dXNlcjpwYXNz", "Bearer", ""],
)
def test_bad_credentials_are_refused(
    client: TestClient, method: str, path: str, header: str
) -> None:
    assert _call(client, method, path, {"Authorization": header}).status_code == 401


@pytest.mark.parametrize(("method", "path"), ADMIN_ONLY)
def test_device_tokens_cannot_use_admin_routes(
    client: TestClient, token: str, method: str, path: str
) -> None:
    assert _call(client, method, path, bearer(token)).status_code == 403


def test_a_revoked_token_is_refused(client: TestClient, token: str) -> None:
    revoke_device(client, "scanner-1")

    assert client.get("/mcp", headers=bearer(token)).status_code == 401


def test_a_device_token_from_before_the_rename_is_still_known(
    client: TestClient, db: Session
) -> None:
    old_token = "ftd_" + "A" * 43  # noqa: S105 - test value
    db.add(Device(id="scanner-1", name="Old shelf", token_hash=hash_token(old_token)))
    db.commit()

    assert client.get("/mcp", headers=bearer(old_token)).status_code == 403


@pytest.fixture
def unconfigured_client(db_url: str) -> Iterator[TestClient]:
    app = create_app(Settings(database_url=db_url, admin_token=None, _env_file=None))
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT) as client:
        yield client


@pytest.mark.parametrize("token", ["", "None", "null"])
def test_without_an_admin_token_configured_admin_routes_are_closed(
    unconfigured_client: TestClient, token: str
) -> None:
    response = unconfigured_client.get("/mcp", headers=bearer(token))

    assert response.status_code == 401


def test_an_empty_admin_token_setting_does_not_open_admin_routes(db_url: str) -> None:
    app = create_app(Settings(database_url=db_url, admin_token="", _env_file=None))
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT) as client:
        assert client.get("/mcp", headers=bearer("")).status_code == 401


def test_oversized_bodies_are_rejected_before_parsing(client: TestClient) -> None:
    body = {"fw_version": "x" * 20_000, "queue_length": 0}

    response = client.post("/mcp", json=body, headers=admin())

    assert response.status_code == 413


def test_oversized_streamed_bodies_are_rejected(client: TestClient) -> None:
    payload = json.dumps({"fw_version": "x" * 20_000, "queue_length": 0}).encode()

    def chunks() -> Iterator[bytes]:
        for start in range(0, len(payload), 1024):
            yield payload[start : start + 1024]

    # A machine token, so that the MCP endpoint reads the body.
    agent = make_token(client)["token"]
    response = client.post(
        "/mcp",
        content=chunks(),
        headers={
            **bearer(agent),
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        },
    )

    assert response.status_code == 413


def test_invalid_content_length_is_rejected(client: TestClient) -> None:
    response = client.post(
        "/mcp",
        content=b"{}",
        headers={**admin(), "Content-Length": "abc"},
    )

    assert response.status_code == 413
