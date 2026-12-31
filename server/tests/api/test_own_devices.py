"""A disabled user's phone is refused, and a session in use stays alive."""

from datetime import timedelta

from api_helpers import (
    bearer,
    browser,
    login,
    make_user,
    over_plain_http,
    set_up_phone,
    signed_in,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role

SIGNED_IN = "/api/v1/printers/current-jobs"  # any route for signed-in Editors


def test_a_disabled_users_phone_is_refused(app: FastAPI, client: TestClient, db: Session) -> None:
    phone = set_up_phone(signed_in(app, Role.EDITOR, username="dan"))
    # A scanner's token is known, but no route here is for one.
    assert client.get(SIGNED_IN, headers=bearer(phone["token"])).status_code == 403
    user = db.scalar(select(User).where(User.username == "dan"))
    assert user is not None
    user.disabled_at = utcnow()
    db.commit()

    response = client.get(SIGNED_IN, headers=bearer(phone["token"]))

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
    make_user(app, "eve", Role.EDITOR)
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
        make_user(app, "eve", Role.EDITOR)
        login(web, "eve")
        _expire_in(app, app.state.settings_store.session_days() / 2 - 1)
        renewed = web.get(SIGNED_IN)

    assert renewed.status_code == 200
    cookie = renewed.headers["set-cookie"]
    assert cookie.startswith("rc_session=")
    assert "HttpOnly" in cookie and "SameSite=strict" in cookie
    assert "secure" not in cookie.lower()


def test_an_expired_session_is_not_renewed(app: FastAPI, client: TestClient) -> None:
    make_user(app, "gus", Role.EDITOR)
    web = browser(app)
    login(web, "gus")
    _expire_in(app, -1)

    response = web.get(SIGNED_IN)

    assert response.status_code == 401
    assert "set-cookie" not in response.headers
