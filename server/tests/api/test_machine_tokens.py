"""Using a machine token: limited to its role, refused once revoked and accepted only from the
LAN (see ADR-0006). Making and revoking them is in `server-rs/tests/machine_tokens.rs`."""

from datetime import datetime, timedelta

import pytest
from api_helpers import (
    INTERNET_CLIENT,
    admin,
    bearer,
    browser,
    make_token,
    revoke_token,
    scan_body,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session
from test_access import ROUTES, _call

from rollcall import auth
from rollcall.auth import hash_token
from rollcall.db.models import MachineToken
from rollcall.db.types import utcnow
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role


@pytest.mark.parametrize(("method", "path", "needed"), ROUTES)
@pytest.mark.parametrize("role", list(Role))
def test_a_token_is_limited_to_its_role(
    client: TestClient, method: str, path: str, needed: Role, role: Role
) -> None:
    made = make_token(client, role)

    status = _call(client, method, path, bearer(made["token"])).status_code

    if role.allows(needed):
        assert status not in (401, 403)
    else:
        assert status == 403


def test_a_revoked_token_is_refused_at_once(client: TestClient) -> None:
    made = make_token(client)
    assert client.get("/api/v1/inventory", headers=bearer(made["token"])).status_code == 200

    revoke_token(client, made["id"])

    assert client.get("/api/v1/inventory", headers=bearer(made["token"])).status_code == 401


def test_a_machine_token_from_before_the_rename_still_works(
    client: TestClient, db: Session
) -> None:
    old_token = "ftm_" + "B" * 43  # noqa: S105 - test value
    db.add(MachineToken(name="Home Assistant", role=Role.VIEWER, token_hash=hash_token(old_token)))
    db.commit()

    assert client.get("/api/v1/inventory", headers=bearer(old_token)).status_code == 200


def test_an_unknown_machine_token_is_refused(client: TestClient) -> None:
    response = client.get("/api/v1/inventory", headers=bearer("rcm_" + "A" * 43))

    assert response.status_code == 401


def test_a_token_is_refused_from_the_internet(app: FastAPI, client: TestClient) -> None:
    made = make_token(client, Role.ADMIN)
    outside = browser(app, INTERNET_CLIENT)

    assert outside.get("/api/v1/inventory", headers=bearer(made["token"])).status_code == 403


def test_a_token_cannot_act_as_a_scanner(client: TestClient) -> None:
    made = make_token(client, Role.ADMIN)
    headers = bearer(made["token"])

    body = scan_body(SyntheticTag(), "lookup")
    assert client.post("/api/v1/scans", json=body, headers=headers).status_code == 403
    heartbeat = {"fw_version": "1.0", "queue_length": 0}
    assert (
        client.post("/api/v1/devices/heartbeat", json=heartbeat, headers=headers).status_code == 403
    )


def test_a_token_is_not_a_signed_in_user(client: TestClient) -> None:
    made = make_token(client, Role.ADMIN)

    assert client.get("/api/v1/push/config", headers=bearer(made["token"])).status_code == 403


def test_the_admin_token_keeps_working(client: TestClient) -> None:
    make_token(client)

    assert client.get("/api/v1/devices", headers=admin()).status_code == 200


# --- Last use ------------------------------------------------------------------------------


def test_last_use_is_recorded_at_most_once_a_minute(
    client: TestClient, db: Session, monkeypatch: pytest.MonkeyPatch
) -> None:
    def last_use() -> datetime | None:
        db.expire_all()
        return db.scalars(select(MachineToken)).one().last_used_at

    made = make_token(client)
    headers = bearer(made["token"])
    start = utcnow()
    monkeypatch.setattr(auth, "utcnow", lambda: start)

    client.get("/api/v1/inventory", headers=headers)
    first = last_use()
    monkeypatch.setattr(auth, "utcnow", lambda: start + timedelta(seconds=30))
    client.get("/api/v1/inventory", headers=headers)
    same = last_use()
    monkeypatch.setattr(auth, "utcnow", lambda: start + timedelta(minutes=2))
    client.get("/api/v1/inventory", headers=headers)
    later = last_use()

    assert first is not None
    assert same == first
    assert later != first
