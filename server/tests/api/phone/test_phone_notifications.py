"""Phone notifications: everyone the notification resolver tells about a failed backup by Phone
gets a Web Push on each of their registered phones, encrypted for that phone and signed with the
server's VAPID key, carrying the kind, the email's subject and sentence, and the page's path.
Never for a disabled user; sent in the background, whether or not email is set up."""

from datetime import UTC, datetime
from pathlib import Path

import pytest
from api_helpers import backup_fails, change_user, choose, person
from email_helpers import email_on
from fake_push_outbox import FakePushOutbox, vapid_claims
from fastapi import FastAPI
from fastapi.testclient import TestClient
from phone_helpers import pushed, register_phone, to, users_phone

from rollcall.config import Settings
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role
from rollcall.main import create_app
from rollcall.notifications.notification import Notification


def test_an_admin_hears_of_a_failed_backup_on_their_phone(
    app: FastAPI, pushes: FakePushOutbox
) -> None:
    phone = users_phone(person(app, "frank", Role.ADMIN))

    backup_fails(app)

    [message] = pushed(app, pushes)
    assert phone.decrypt(message) == {
        "kind": "backup_failed",
        "title": "Backup failed",
        "text": "Last night's backup failed: the disk is full.",
        "path": "/settings",
    }
    assert message.endpoint == phone.endpoint
    claims = vapid_claims(message, app.state.vapid_keys.public)
    assert claims["sub"].startswith("mailto:")
    assert claims["exp"] > datetime.now(UTC).timestamp()
    assert message.headers["TTL"] == str(7 * 24 * 3600)
    assert message.headers["Urgency"] == "normal"
    assert message.headers["Content-Type"] == "application/octet-stream"
    assert len(message.body) < 4096


def test_each_registered_phone_of_each_person_told_gets_it(
    app: FastAPI, pushes: FakePushOutbox
) -> None:
    frank = person(app, "frank", Role.ADMIN)
    phones = [users_phone(frank, f"https://push.example.com/frank{n}") for n in (1, 2)]
    phones.append(users_phone(person(app, "mia", Role.ADMIN), "https://push.example.com/mia"))
    person(app, "nophone", Role.ADMIN)
    # Only Admins are told of a backup.
    users_phone(person(app, "eddie", Role.EDITOR), "https://push.example.com/eddie")

    backup_fails(app)

    messages = pushed(app, pushes)
    assert sorted(m.endpoint for m in messages) == sorted(phone.endpoint for phone in phones)
    for phone in phones:
        assert [p["kind"] for p in to(phone, messages)] == ["backup_failed"]


def test_a_kind_turned_off_for_phone_isnt_sent_to_the_phone(
    app: FastAPI, pushes: FakePushOutbox
) -> None:
    frank = person(app, "frank", Role.ADMIN)
    users_phone(frank)
    choose(frank, "backup_failed", "phone", False)

    backup_fails(app)

    assert pushed(app, pushes) == []


def test_a_disabled_user_gets_none(app: FastAPI, pushes: FakePushOutbox) -> None:
    frank = person(app, "frank", Role.ADMIN)
    users_phone(frank)
    change_user(frank, disabled_at=utcnow())

    backup_fails(app)

    assert pushed(app, pushes) == []


def test_phones_hear_whether_or_not_email_is_set_up(app: FastAPI, pushes: FakePushOutbox) -> None:
    phone = users_phone(person(app, "frank", Role.ADMIN))

    backup_fails(app, "before email")
    email_on(app)
    backup_fails(app, "after email")

    texts = [p["text"] for p in to(phone, pushed(app, pushes))]
    assert sorted(texts) == [
        "Last night's backup failed: after email.",
        "Last night's backup failed: before email.",
    ]


def test_the_nightly_backup_tells_them(db_url: str, tmp_path: Path, pushes: FakePushOutbox) -> None:
    folder = tmp_path / "backups"
    folder.write_text("not a folder")
    settings = Settings(database_url=db_url, backup_dir=folder, _env_file=None)
    app = create_app(settings, push_transport=pushes)
    with TestClient(app):
        phone = users_phone(person(app, "frank", Role.ADMIN))

        app.state.backups.run_once(datetime(2026, 11, 22, 3, 0, tzinfo=UTC))

        [payload] = to(phone, pushed(app, pushes))
    assert payload["kind"] == "backup_failed"
    assert payload["text"].startswith("Last night's backup failed: ")


def test_a_push_service_failing_never_fails_the_caller(
    app: FastAPI, pushes: FakePushOutbox
) -> None:
    users_phone(person(app, "frank", Role.ADMIN))
    pushes.answer(None, None, 503, 429)

    backup_fails(app)


def test_a_gone_endpoint_is_dropped_at_once(app: FastAPI, pushes: FakePushOutbox) -> None:
    gone = users_phone(person(app, "frank", Role.ADMIN), "https://push.example.com/gone")

    for status in (404, 410):
        pushes.answer(status)
        backup_fails(app)
        assert pushed(app, pushes) == []
        attempts = pushes.attempts
        backup_fails(app)
        pushed(app, pushes)
        # Nothing more is tried for the dropped phone.
        assert pushes.attempts == attempts
        register_phone(app, gone)


def test_a_notification_that_cant_be_built_is_logged_by_type_and_dropped(
    app: FastAPI, caplog: pytest.LogCaptureFixture
) -> None:
    def build() -> list[Notification]:
        raise RuntimeError("secret detail")

    with app.state.session_factory() as session:
        app.state.notifier.send(session, build)

    assert "unexpected RuntimeError" in caplog.text
    assert "secret detail" not in caplog.text
