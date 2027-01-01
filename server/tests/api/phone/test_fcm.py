"""Phone notifications through Google's push service (FCM), for phones of the google flavor:
registered with the phone's FCM token, sent with the HTTP v1 API and an OAuth access token
from the service-account key, with the same payload and failure rules as Web Push."""

import json
import time

import pytest
from api_helpers import Person, backup_fails, person, save_settings, set_up_phone
from fake_push_outbox import (
    FCM,
    FIREBASE,
    FakePushOutbox,
    FcmPhone,
    ServiceAccount,
    assertion_claims,
    service_account,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient
from phone_helpers import pushed, register_phone, send_now
from pydantic import SecretStr

from rollcall.config import Settings
from rollcall.domain.enums import Role
from rollcall.main import create_app
from rollcall.push.messages import Outcome, Result

SEND_URL = f"{FCM}rollcall-test/messages:send"


@pytest.fixture
def account(app: FastAPI) -> ServiceAccount:
    """Firebase set up on the Settings page."""
    account = service_account()
    save_settings(app, {**FIREBASE, "firebase_service_account": account.json})
    return account


def fcm_phone(user: Person, token: str = "fcm-token_abc:123-XYZ") -> FcmPhone:  # noqa: S107
    phone = FcmPhone(token)
    phone.device_id = set_up_phone(user)
    register_phone(user.app, phone)
    return phone


def test_a_phone_with_an_fcm_token_is_sent_a_notification(
    app: FastAPI, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    user = person(app, "vic", Role.VIEWER)
    phone = fcm_phone(user)

    assert send_now(app, phone.device_id).outcome == Outcome.SENT

    [message] = pushes.sent
    assert message.endpoint == SEND_URL
    assert message.headers["Authorization"] == "Bearer fake-access-token-1"
    assert message.headers["Content-Type"] == "application/json"
    assert json.loads(message.body) == {
        "message": {
            "token": phone.token,
            "data": {
                "kind": "test",
                "title": "Title",
                "text": "Text",
                "path": "/",
            },
            "android": {"priority": "high", "ttl": f"{7 * 24 * 3600}s"},
        }
    }


def test_the_access_token_is_asked_for_with_the_service_account_key(
    app: FastAPI, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    user = person(app, "vic", Role.VIEWER)
    phone = fcm_phone(user)

    send_now(app, phone.device_id)

    [assertion] = pushes.assertions
    claims = assertion_claims(assertion, account)
    assert claims["iss"] == account.email
    assert claims["scope"] == "https://www.googleapis.com/auth/firebase.messaging"
    assert claims["aud"] == "https://oauth2.googleapis.com/token"
    assert claims["iat"] <= time.time() < claims["exp"] <= claims["iat"] + 3600


def test_the_access_token_is_kept_until_it_nearly_expires(
    app: FastAPI, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    frank = person(app, "frank", Role.ADMIN)
    fcm_phone(frank)

    backup_fails(app)
    backup_fails(app)
    pushed(app, pushes)

    assert len(pushes.assertions) == 1


def test_a_notification_reaches_an_fcm_phone_with_the_web_push_payload(
    app: FastAPI, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    frank = person(app, "frank", Role.ADMIN)
    phone = fcm_phone(frank)

    backup_fails(app)

    assert phone.data(pushed(app, pushes)) == [
        {
            "kind": "backup_failed",
            "title": "Backup failed",
            "text": "Last night's backup failed: the disk is full.",
            "path": "/settings",
        }
    ]


def test_an_unregistered_token_is_dropped_at_once(
    app: FastAPI, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    frank = person(app, "frank", Role.ADMIN)
    fcm_phone(frank)
    # FCM answers 404 (UNREGISTERED) for a token whose app was uninstalled.
    pushes.answer(404)
    backup_fails(app)
    assert pushed(app, pushes) == []
    attempts = pushes.attempts

    backup_fails(app)
    pushed(app, pushes)

    assert pushes.attempts == attempts


def test_without_firebase_an_fcm_phone_gets_nothing(app: FastAPI, pushes: FakePushOutbox) -> None:
    phone = fcm_phone(person(app, "vic", Role.VIEWER))

    result = send_now(app, phone.device_id)

    assert result == Result(Outcome.NOWHERE, "Firebase isn't set up on this server.")
    assert pushes.attempts == 0


def test_a_bad_key_from_env_leaves_firebase_off(db_url: str, pushes: FakePushOutbox) -> None:
    settings = Settings(
        database_url=db_url,
        **FIREBASE,
        firebase_service_account=SecretStr('{"type": "service_account"}'),
        _env_file=None,
    )
    app = create_app(settings, push_transport=pushes)
    with TestClient(app):
        phone = fcm_phone(person(app, "vic", Role.VIEWER))

        assert send_now(app, phone.device_id).outcome == Outcome.NOWHERE
    assert pushes.attempts == 0


def test_a_refused_key_is_a_failure_that_never_repeats_google(
    app: FastAPI, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    user = person(app, "vic", Role.VIEWER)
    phone = fcm_phone(user)
    pushes.refuse_tokens()

    result = send_now(app, phone.device_id)

    assert result == Result(Outcome.FAILED, "Google refused the Firebase service-account key.")
