"""Security suite: the Firebase service-account key is never logged, and can't be
read without the settings key; its OAuth access tokens and a phone's FCM token are never
logged. The settings themselves are the front door's (`server-rs/tests/settings.rs`)."""

import logging

import pytest
from api_helpers import backup_fails, person, save_settings, set_up_phone
from fake_push_outbox import FIREBASE, FakePushOutbox, FcmPhone, service_account
from fastapi import FastAPI
from phone_helpers import pushed, register_phone

from rollcall.app_settings.crypto import SecretBox, Unreadable, new_key_text, parse_key
from rollcall.db.models import Setting
from rollcall.domain.enums import Role

KEY = "firebase_service_account"


def _set_up(app: FastAPI) -> str:
    key = service_account().json
    save_settings(app, {**FIREBASE, KEY: key})
    return key


def _pem_body(key: str) -> str:
    """A line from the middle of the key's PEM: what would show if any of it leaked."""
    return key.split("\\n")[5]


def test_the_key_is_never_logged(
    app: FastAPI, pushes: FakePushOutbox, caplog: pytest.LogCaptureFixture
) -> None:
    caplog.set_level(logging.DEBUG)
    key = _set_up(app)
    frank = person(app, "frank", Role.ADMIN)
    phone = FcmPhone()
    phone.device_id = set_up_phone(frank)
    register_phone(app, phone)

    backup_fails(app)
    assert len(pushed(app, pushes)) == 1

    secret = _pem_body(key)
    assert len(secret) > 40
    for text in (secret, "PRIVATE KEY", "fake-access-token", phone.token):
        assert text not in caplog.text


def test_the_key_is_stored_sealed_and_unreadable_without_the_settings_key(app: FastAPI) -> None:
    key = _set_up(app)
    with app.state.session_factory() as session:
        stored = session.get(Setting, KEY)

    assert stored is not None and stored.secret
    assert _pem_body(key) not in stored.value
    with pytest.raises(Unreadable):
        SecretBox(parse_key(new_key_text())).open(KEY, stored.value)
