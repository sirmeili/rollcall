"""Phone notifications through Google's push service (FCM), for phones of the google flavor:
registered with the phone's FCM token, sent with the HTTP v1 API and an OAuth access token
from the service-account key, with the same payload and failure rules as Web Push."""

import json
import time

import pytest
from api_helpers import (
    ADMIN_TOKEN,
    BASE_URL,
    LAN_CLIENT,
    save_settings,
    set_up_phone,
    signed_in,
)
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
from request_helpers import person, submitted
from test_photos import jpeg, move, printing, uploaded_photo

from rollcall.config import Settings
from rollcall.domain.enums import Role
from rollcall.main import create_app
from rollcall.push.messages import Outcome, Result

TITLE = "Lithophane lamp shade"
SEND_URL = f"{FCM}rollcall-test/messages:send"


@pytest.fixture
def account(client: TestClient) -> ServiceAccount:
    """Firebase set up on the Settings page."""
    account = service_account()
    save_settings(client, {**FIREBASE, "firebase_service_account": account.json})
    return account


def fcm_phone(user: TestClient, token: str = "fcm-token_abc:123-XYZ") -> FcmPhone:  # noqa: S107
    phone = FcmPhone(token)
    phone.device_id = set_up_phone(user)["id"]
    register_phone(user.app, phone)  # type: ignore[arg-type]
    return phone


def test_a_phone_with_an_fcm_token_is_sent_a_notification(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    user = signed_in(app, Role.VIEWER)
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
    app: FastAPI, client: TestClient, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    user = signed_in(app, Role.VIEWER)
    phone = fcm_phone(user)

    send_now(app, phone.device_id)

    [assertion] = pushes.assertions
    claims = assertion_claims(assertion, account)
    assert claims["iss"] == account.email
    assert claims["scope"] == "https://www.googleapis.com/auth/firebase.messaging"
    assert claims["aud"] == "https://oauth2.googleapis.com/token"
    assert claims["iat"] <= time.time() < claims["exp"] <= claims["iat"] + 3600


def test_the_access_token_is_kept_until_it_nearly_expires(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    fcm_phone(frank)
    sam = person(app, "sam")

    submitted(sam, title=TITLE)
    submitted(sam, title="Again")
    pushed(app, pushes)

    assert len(pushes.assertions) == 1


def test_a_notification_reaches_an_fcm_phone_with_the_web_push_payload(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    phone = fcm_phone(frank)

    request_id = submitted(person(app, "sam"), title=TITLE)["id"]

    assert phone.data(pushed(app, pushes)) == [
        {
            "kind": "new_request",
            "title": f"New print request from sam: {TITLE}",
            "text": f'sam submitted a new print request: "{TITLE}".',
            "path": f"/requests/{request_id}",
        }
    ]


def test_a_done_notification_names_its_photo_to_an_fcm_phone_too(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    sam = person(app, "sam")
    phone = fcm_phone(sam)
    frank = person(app, "frank", Role.ADMIN, requester=False)
    request_id = printing(sam, frank)
    pushed(app, pushes)
    photo = uploaded_photo(frank, jpeg((60, 40)))

    assert move(frank, request_id, "printing", "done", photo_ids=[photo]).status_code == 200

    [done] = phone.data(pushed(app, pushes))
    assert done["photo"] == f"/api/v1/requests/{request_id}/photos/{photo}"


def test_an_unregistered_token_is_dropped_at_once(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    fcm_phone(frank)
    sam = person(app, "sam")
    # FCM answers 404 (UNREGISTERED) for a token whose app was uninstalled.
    pushes.answer(404)
    submitted(sam, title=TITLE)
    assert pushed(app, pushes) == []
    attempts = pushes.attempts

    submitted(sam, title="Again")
    pushed(app, pushes)

    assert pushes.attempts == attempts


def test_without_firebase_an_fcm_phone_gets_nothing(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    phone = fcm_phone(signed_in(app, Role.VIEWER))

    result = send_now(app, phone.device_id)

    assert result == Result(Outcome.NOWHERE, "Firebase isn't set up on this server.")
    assert pushes.attempts == 0


def test_a_bad_key_from_env_leaves_firebase_off(db_url: str, pushes: FakePushOutbox) -> None:
    settings = Settings(
        database_url=db_url,
        admin_token=ADMIN_TOKEN,
        **FIREBASE,
        firebase_service_account=SecretStr('{"type": "service_account"}'),
        _env_file=None,
    )
    app = create_app(settings, push_transport=pushes)
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT):
        phone = fcm_phone(signed_in(app, Role.VIEWER))

        assert send_now(app, phone.device_id).outcome == Outcome.NOWHERE
    assert pushes.attempts == 0


def test_a_refused_key_is_a_failure_that_never_repeats_google(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox, account: ServiceAccount
) -> None:
    user = signed_in(app, Role.VIEWER)
    phone = fcm_phone(user)
    pushes.refuse_tokens()

    result = send_now(app, phone.device_id)

    assert result == Result(Outcome.FAILED, "Google refused the Firebase service-account key.")
