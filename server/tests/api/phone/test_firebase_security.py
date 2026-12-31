"""Security suite: the Firebase service-account key is never logged, and can't be
read without the settings key; its OAuth access tokens and a phone's FCM token are never
logged. The settings themselves are the front door's (`server-rs/tests/settings.rs`)."""

import logging

import pytest
from api_helpers import save_settings, set_up_phone
from fake_push_outbox import FIREBASE, FakePushOutbox, FcmPhone, service_account
from fastapi import FastAPI
from fastapi.testclient import TestClient
from phone_helpers import pushed, register_phone
from request_helpers import person, submitted

from rollcall.app_settings.crypto import SecretBox, Unreadable, new_key_text, parse_key
from rollcall.db.models import Setting
from rollcall.domain.enums import Role

KEY = "firebase_service_account"


def _set_up(client: TestClient) -> str:
    key = service_account().json
    save_settings(client, {**FIREBASE, KEY: key})
    return key


def _pem_body(key: str) -> str:
    """A line from the middle of the key's PEM: what would show if any of it leaked."""
    return key.split("\\n")[5]


def test_the_key_is_never_logged(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox, caplog: pytest.LogCaptureFixture
) -> None:
    caplog.set_level(logging.DEBUG)
    key = _set_up(client)
    frank = person(app, "frank", Role.ADMIN, requester=False)
    phone = FcmPhone()
    phone.device_id = set_up_phone(frank)["id"]
    register_phone(app, phone)

    submitted(person(app, "sam"), title="Lamp")
    assert len(pushed(app, pushes)) == 1

    secret = _pem_body(key)
    assert len(secret) > 40
    for text in (secret, "PRIVATE KEY", "fake-access-token", phone.token):
        assert text not in caplog.text


def test_the_key_is_stored_sealed_and_unreadable_without_the_settings_key(
    app: FastAPI, client: TestClient
) -> None:
    key = _set_up(client)
    with app.state.session_factory() as session:
        stored = session.get(Setting, KEY)

    assert stored is not None and stored.secret
    assert _pem_body(key) not in stored.value
    with pytest.raises(Unreadable):
        SecretBox(parse_key(new_key_text())).open(KEY, stored.value)
