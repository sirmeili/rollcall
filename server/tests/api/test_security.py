"""Security suite (see docs/testing.md): unauthenticated access refused,
scopes enforced, oversized payloads rejected."""

import json
from collections.abc import Iterator

import pytest
from api_helpers import BASE_URL, LAN_CLIENT, bearer
from fastapi.testclient import TestClient

from rollcall.config import Settings
from rollcall.main import create_app

PROTECTED = [
    ("post", "/api/v1/devices/heartbeat"),
    ("get", "/api/v1/devices"),
    ("post", "/api/v1/devices"),
    ("post", "/api/v1/devices/scanner-1/revoke"),
    ("delete", "/api/v1/devices/scanner-1"),
]
ADMIN_ONLY = [
    ("get", "/api/v1/devices"),
    ("post", "/api/v1/devices"),
    ("post", "/api/v1/devices/scanner-1/revoke"),
    ("delete", "/api/v1/devices/scanner-1"),
]


def _call(client: TestClient, method: str, path: str, headers: dict[str, str] | None = None):  # noqa: ANN202
    if method in ("post",):
        return client.post(path, json={}, headers=headers)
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


@pytest.fixture
def unconfigured_client(db_url: str) -> Iterator[TestClient]:
    app = create_app(Settings(database_url=db_url, admin_token=None, _env_file=None))
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT) as client:
        yield client


@pytest.mark.parametrize("token", ["", "None", "null"])
def test_without_an_admin_token_configured_admin_routes_are_closed(
    unconfigured_client: TestClient, token: str
) -> None:
    response = unconfigured_client.get("/api/v1/devices", headers=bearer(token))

    assert response.status_code == 401


def test_an_empty_admin_token_setting_does_not_open_admin_routes(db_url: str) -> None:
    app = create_app(Settings(database_url=db_url, admin_token="", _env_file=None))
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT) as client:
        assert client.get("/api/v1/devices", headers=bearer("")).status_code == 401


def test_oversized_bodies_are_rejected_before_parsing(client: TestClient, token: str) -> None:
    body = {"fw_version": "x" * 20_000, "queue_length": 0}

    response = client.post("/api/v1/devices/heartbeat", json=body, headers=bearer(token))

    assert response.status_code == 413


def test_oversized_streamed_bodies_are_rejected(client: TestClient, token: str) -> None:
    payload = json.dumps({"fw_version": "x" * 20_000, "queue_length": 0}).encode()

    def chunks() -> Iterator[bytes]:
        for start in range(0, len(payload), 1024):
            yield payload[start : start + 1024]

    response = client.post(
        "/api/v1/devices/heartbeat",
        content=chunks(),
        headers={**bearer(token), "Content-Type": "application/json"},
    )

    assert response.status_code == 413


def test_invalid_content_length_is_rejected(client: TestClient, token: str) -> None:
    response = client.post(
        "/api/v1/devices/heartbeat",
        content=b"{}",
        headers={**bearer(token), "Content-Length": "abc"},
    )

    assert response.status_code == 413
