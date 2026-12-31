"""A user's phone: its scans are the user's and follow the user's role. And a session in use
stays alive."""

from datetime import timedelta
from uuid import UUID

from api_helpers import (
    bearer,
    browser,
    login,
    make_user,
    over_plain_http,
    scan_body,
    set_up_phone,
    shown_events,
    signed_in,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Event, User
from rollcall.db.types import utcnow
from rollcall.decoder.synthetic import SyntheticTag
from rollcall.domain.enums import Role

SIGNED_IN = "/api/v1/shopping-list"  # any route for signed-in users


def test_an_editors_phone_records_scans_as_the_editor(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    phone = set_up_phone(signed_in(app, Role.EDITOR, username="ann"))
    body = scan_body(SyntheticTag(), "received", device_id=phone["id"])

    response = client.post("/api/v1/scans", json=body, headers=bearer(phone["token"]))

    assert response.status_code == 200, response.text
    event = db.scalar(select(Event))
    assert event is not None and event.user is not None
    assert (event.device_id, event.user.username) == (phone["id"], "ann")
    [entry] = shown_events(client)
    assert (entry["username"], entry["device_name"]) == ("ann", "Pixel 9")

    undo = client.post(f"/api/v1/events/{body['event_id']}/revert", headers=bearer(phone["token"]))
    assert undo.status_code == 200, undo.text
    revert = db.get(Event, UUID(undo.json()["revert_event_id"]))
    assert revert is not None and revert.user_id == event.user_id


def test_a_viewers_phone_looks_spools_up_but_records_nothing(
    app: FastAPI, client: TestClient, db: Session, token: str
) -> None:
    phone = set_up_phone(signed_in(app, Role.VIEWER))
    tag = SyntheticTag()
    headers = bearer(phone["token"])

    lookup = client.post(
        "/api/v1/scans", json=scan_body(tag, "lookup", device_id=phone["id"]), headers=headers
    )
    assert lookup.status_code == 200
    # Nothing to record: only Cancel for a spool the server does not know yet.
    assert lookup.json()["actions"] == [None, None, "cancel"]
    assert lookup.json()["suggested"] is None

    for action in ("received", "opened", "empty"):
        refused = client.post(
            "/api/v1/scans", json=scan_body(tag, action, device_id=phone["id"]), headers=headers
        )
        assert refused.status_code == 403
        assert "look spools up but not record" in refused.json()["detail"]
    assert db.scalars(select(Event)).all() == []

    # Undo doesn't work either, even of a shared scanner's.
    shared = scan_body(tag, "received")
    assert client.post("/api/v1/scans", json=shared, headers=bearer(token)).status_code == 200
    undo = client.post(f"/api/v1/events/{shared['event_id']}/revert", headers=headers)
    assert undo.status_code == 403

    # Once the spool is known, Info shows it.
    known = client.post(
        "/api/v1/scans", json=scan_body(tag, "lookup", device_id=phone["id"]), headers=headers
    )
    assert known.json()["actions"] == ["info", None, "cancel"]
    assert known.json()["spool"] is not None


def test_a_role_change_applies_to_the_phone_at_once(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    phone = set_up_phone(signed_in(app, Role.EDITOR, username="cat"))
    user = db.scalar(select(User).where(User.username == "cat"))
    assert user is not None
    user.role = Role.VIEWER
    db.commit()

    body = scan_body(SyntheticTag(), "opened", device_id=phone["id"])
    response = client.post("/api/v1/scans", json=body, headers=bearer(phone["token"]))

    assert response.status_code == 403


def test_a_disabled_users_phone_is_refused(app: FastAPI, client: TestClient, db: Session) -> None:
    phone = set_up_phone(signed_in(app, Role.EDITOR, username="dan"))
    user = db.scalar(select(User).where(User.username == "dan"))
    assert user is not None
    user.disabled_at = utcnow()
    db.commit()

    body = scan_body(SyntheticTag(), "lookup", device_id=phone["id"])
    response = client.post("/api/v1/scans", json=body, headers=bearer(phone["token"]))

    assert response.status_code == 401


# --- Sessions in use stay alive ---------------------------------------------------------


def _expire_in(app: FastAPI, days: float) -> None:
    from rollcall.db.models import UserSession

    with app.state.session_factory() as session:
        for found in session.scalars(select(UserSession)):
            found.expires_at = utcnow() + timedelta(days=days)
        session.commit()


def _expiry(app: FastAPI) -> timedelta:
    from rollcall.db.models import UserSession

    with app.state.session_factory() as session:
        found = session.scalars(select(UserSession)).one()
        return found.expires_at - utcnow()


def test_a_session_in_use_is_renewed_when_half_its_time_is_gone(
    app: FastAPI, client: TestClient
) -> None:
    make_user(app, "eve", Role.VIEWER)
    web = browser(app)
    login(web, "eve")
    days = app.state.settings_store.session_days()

    fresh = web.get(SIGNED_IN)
    assert fresh.status_code == 200
    assert "set-cookie" not in fresh.headers  # plenty of time left: nothing changes

    _expire_in(app, days / 2 - 1)
    renewed = web.get(SIGNED_IN)

    assert renewed.status_code == 200
    cookie = renewed.headers["set-cookie"]
    assert cookie.startswith("rc_session=")
    assert f"Max-Age={days * 24 * 3600}" in cookie
    assert "HttpOnly" in cookie and "SameSite=strict" in cookie and "Secure" in cookie
    assert _expiry(app) > timedelta(days=days - 1)
    # The renewed cookie keeps working, and the next request has nothing to renew.
    again = web.get(SIGNED_IN)
    assert again.status_code == 200 and "set-cookie" not in again.headers


def test_a_renewed_cookie_drops_the_secure_flag_when_cookie_secure_is_false(
    db_url: str,
) -> None:
    with over_plain_http(db_url) as (app, web):
        make_user(app, "eve", Role.VIEWER)
        login(web, "eve")
        _expire_in(app, app.state.settings_store.session_days() / 2 - 1)
        renewed = web.get(SIGNED_IN)

    assert renewed.status_code == 200
    cookie = renewed.headers["set-cookie"]
    assert cookie.startswith("rc_session=")
    assert "HttpOnly" in cookie and "SameSite=strict" in cookie
    assert "secure" not in cookie.lower()


def test_an_expired_session_is_not_renewed(app: FastAPI, client: TestClient) -> None:
    make_user(app, "gus", Role.VIEWER)
    web = browser(app)
    login(web, "gus")
    _expire_in(app, -1)

    response = web.get(SIGNED_IN)

    assert response.status_code == 401
    assert "set-cookie" not in response.headers
