"""Security suite (see docs/testing.md): unauthenticated access refused, revoked
tokens refused, scopes enforced, oversized payloads rejected, no UIDs in normal logs."""

import json
import logging
from collections.abc import Iterator
from uuid import uuid4

import pytest
from api_helpers import (
    BASE_URL,
    LAN_CLIENT,
    admin,
    bearer,
    register,
    revoke_device,
    scan,
    scan_body,
)
from fastapi.testclient import TestClient
from sqlalchemy.orm import Session

from rollcall.auth import hash_token
from rollcall.config import Settings
from rollcall.db.models import Device
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.main import create_app

PROTECTED = [
    ("post", "/api/v1/scans"),
    ("get", "/api/v1/printers"),
    ("post", "/api/v1/printers"),
    ("patch", "/api/v1/printers/1"),
    ("delete", "/api/v1/printers/1"),
    ("post", f"/api/v1/events/{uuid4()}/revert"),
]
ADMIN_ONLY = [
    ("get", "/api/v1/printers"),
    ("post", "/api/v1/printers"),
    ("patch", "/api/v1/printers/1"),
    ("delete", "/api/v1/printers/1"),
]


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


def test_the_admin_token_cannot_submit_scans(client: TestClient) -> None:
    body = scan_body(SyntheticTag(), "lookup")

    assert client.post("/api/v1/scans", json=body, headers=admin()).status_code == 403


def test_a_revoked_token_is_refused_everywhere(client: TestClient, token: str) -> None:
    received = scan(client, token, SyntheticTag(), "received")
    revoke_device(client, "scanner-1")

    body = scan_body(SyntheticTag(), "lookup")
    assert client.post("/api/v1/scans", json=body, headers=bearer(token)).status_code == 401
    revert = client.post(f"/api/v1/events/{received['event_id']}/revert", headers=bearer(token))
    assert revert.status_code == 401


@pytest.fixture
def unconfigured_client(db_url: str) -> Iterator[TestClient]:
    app = create_app(Settings(database_url=db_url, admin_token=None, _env_file=None))
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT) as client:
        yield client


@pytest.mark.parametrize("token", ["", "None", "null"])
def test_without_an_admin_token_configured_admin_routes_are_closed(
    unconfigured_client: TestClient, token: str
) -> None:
    response = unconfigured_client.get("/api/v1/printers", headers=bearer(token))

    assert response.status_code == 401


def test_an_empty_admin_token_setting_does_not_open_admin_routes(db_url: str) -> None:
    app = create_app(Settings(database_url=db_url, admin_token="", _env_file=None))
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT) as client:
        assert client.get("/api/v1/printers", headers=bearer("")).status_code == 401


def test_oversized_bodies_are_rejected_before_parsing(client: TestClient, token: str) -> None:
    body = scan_body(SyntheticTag(), "lookup", fw_version="x" * 20_000)

    response = client.post("/api/v1/scans", json=body, headers=bearer(token))

    assert response.status_code == 413


def test_oversized_streamed_bodies_are_rejected(client: TestClient, token: str) -> None:
    payload = json.dumps(scan_body(SyntheticTag(), "lookup", fw_version="x" * 20_000)).encode()

    def chunks() -> Iterator[bytes]:
        for start in range(0, len(payload), 1024):
            yield payload[start : start + 1024]

    response = client.post(
        "/api/v1/scans",
        content=chunks(),
        headers={**bearer(token), "Content-Type": "application/json"},
    )

    assert response.status_code == 413


def test_invalid_content_length_is_rejected(client: TestClient, token: str) -> None:
    response = client.post(
        "/api/v1/scans", content=b"{}", headers={**bearer(token), "Content-Length": "abc"}
    )

    assert response.status_code == 413


def test_tag_and_tray_uids_are_not_logged_above_debug(
    client: TestClient, token: str, caplog: pytest.LogCaptureFixture
) -> None:
    tag = SyntheticTag()
    caplog.set_level(logging.INFO)

    scan(client, token, tag, "received")
    scan(client, token, tag, "opened", read_ok=False, blocks=[])

    logged = " ".join(r.getMessage() for r in caplog.records)
    assert "received scan from scanner-1" in logged
    assert tag.tag_uid.hex().upper() not in logged
    assert tag.tray_uid.hex().upper() not in logged


def test_uids_do_appear_at_debug_level(
    client: TestClient, token: str, caplog: pytest.LogCaptureFixture
) -> None:
    tag = SyntheticTag()
    caplog.set_level(logging.DEBUG, logger="rollcall")

    scan(client, token, tag, "received")

    assert tag.tray_uid.hex().upper() in " ".join(r.getMessage() for r in caplog.records)


def test_a_second_device_is_independent(client: TestClient) -> None:
    first, second = register(client, "scanner-1"), register(client, "scanner-2")

    assert scan(client, first, SyntheticTag(), "lookup")["feedback"] == "ok"
    assert scan(client, second, SyntheticTag(), "lookup", device_id="scanner-2")["feedback"] == "ok"


def test_a_device_token_from_before_the_rename_still_scans(client: TestClient, db: Session) -> None:
    old_token = "ftd_" + "A" * 43  # noqa: S105 - test value
    db.add(Device(id="scanner-1", name="Old shelf", token_hash=hash_token(old_token)))
    db.commit()

    response = client.post(
        "/api/v1/scans", json=scan_body(SyntheticTag(), "lookup"), headers=bearer(old_token)
    )

    assert response.status_code == 200, response.text
