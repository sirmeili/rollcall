"""Phone notifications: everyone the notification resolver tells about a kind by Phone gets a
Web Push on each of their registered phones, encrypted for that phone and signed with the
server's VAPID key, carrying the kind, the email's subject and sentence, and the page's path.
Never about what they did themselves, nor for a disabled user; sent in the background, whether
or not email is set up."""

from datetime import UTC, datetime
from pathlib import Path

import pytest
from api_helpers import (
    ADMIN_TOKEN,
    BASE_URL,
    LAN_CLIENT,
    change_user,
    choose,
    signed_in,
)
from email_helpers import email_on
from fake_push_outbox import FakePushOutbox, vapid_claims
from fastapi import FastAPI
from fastapi.testclient import TestClient
from phone_helpers import pushed, register_phone, to, users_phone
from request_helpers import move, person, printing, submitted

from rollcall.config import Settings
from rollcall.db.types import utcnow
from rollcall.domain.enums import Role
from rollcall.main import create_app
from rollcall.notifications.notification import Notification

TITLE = "Lithophane lamp shade"


def test_an_admin_hears_of_a_new_request_on_their_phone(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    phone = users_phone(frank)
    sam = person(app, "sam")

    request_id = submitted(sam, title=TITLE)["id"]

    [message] = pushed(app, pushes)
    assert phone.decrypt(message) == {
        "kind": "new_request",
        "title": f"New print request from sam: {TITLE}",
        "text": f'sam submitted a new print request: "{TITLE}".',
        "path": f"/requests/{request_id}",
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
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    franks = [users_phone(frank, f"https://push.example.com/frank{n}") for n in (1, 2)]
    eddie = person(app, "eddie", Role.EDITOR, requester=False)
    eddies = users_phone(eddie, "https://push.example.com/eddie")
    person(app, "nophone", Role.ADMIN, requester=False)

    submitted(person(app, "sam"), title=TITLE)

    messages = pushed(app, pushes)
    assert sorted(m.endpoint for m in messages) == sorted(
        [franks[0].endpoint, franks[1].endpoint, eddies.endpoint]
    )
    for phone in (*franks, eddies):
        assert [p["kind"] for p in to(phone, messages)] == ["new_request"]


def test_nobody_hears_of_what_they_did_themselves(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    boss = person(app, "boss", Role.ADMIN, requester=True)
    users_phone(boss)

    submitted(boss, title=TITLE)

    assert pushed(app, pushes) == []


def test_a_kind_turned_off_for_phone_isnt_sent_to_the_phone(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    users_phone(frank)
    choose(frank, "new_request", "phone", False)

    submitted(person(app, "sam"), title=TITLE)

    assert pushed(app, pushes) == []


def test_a_disabled_user_gets_none(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    users_phone(frank)
    person(app, "boss", Role.ADMIN, requester=False)
    change_user(frank, disabled_at=utcnow())

    submitted(person(app, "sam"), title=TITLE)

    assert pushed(app, pushes) == []


def test_phones_hear_whether_or_not_email_is_set_up(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    phone = users_phone(frank)
    sam = person(app, "sam")

    submitted(sam, title="Before email")
    email_on(client)
    submitted(sam, title="After email")

    titles = [p["title"] for p in to(phone, pushed(app, pushes))]
    assert sorted(titles) == [
        "New print request from sam: After email",
        "New print request from sam: Before email",
    ]


def test_a_requester_hears_of_their_request_moving(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    sam = person(app, "sam")
    phone = users_phone(sam)
    frank = person(app, "frank", Role.ADMIN, requester=False)
    request_id = printing(sam, frank)
    pushed(app, pushes)

    assert move(frank, request_id, "printing", "done").status_code == 200

    path = f"/requests/{request_id}"
    assert to(phone, pushed(app, pushes)) == [
        {
            "kind": "request_update",
            "title": "Your print is done: Lithophane lamp shade",
            "text": 'Your print "Lithophane lamp shade" is done.',
            "path": path,
        },
    ]


def test_admins_hear_of_a_failed_backup_on_their_phone(
    db_url: str, tmp_path: Path, pushes: FakePushOutbox
) -> None:
    folder = tmp_path / "backups"
    folder.write_text("not a folder")
    settings = Settings(
        database_url=db_url, admin_token=ADMIN_TOKEN, backup_dir=folder, _env_file=None
    )
    app = create_app(settings, push_transport=pushes)
    with TestClient(app, base_url=BASE_URL, client=LAN_CLIENT):
        frank = signed_in(app, Role.ADMIN, username="frank")
        phone = users_phone(frank)

        app.state.backups.run_once(datetime(2026, 11, 22, 3, 0, tzinfo=UTC))

        [payload] = to(phone, pushed(app, pushes))
    assert payload["kind"] == "backup_failed"
    assert payload["title"] == "Backup failed"
    assert payload["text"].startswith("Last night's backup failed: ")
    assert payload["path"] == "/settings"


def test_a_push_service_failing_never_fails_the_change(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    frank = person(app, "frank", Role.ADMIN, requester=False)
    users_phone(frank)
    pushes.answer(None, None, 503, 429)

    # It answers 201 as ever.
    submitted(person(app, "sam"), title=TITLE)


def test_a_gone_endpoint_is_dropped_at_once(
    app: FastAPI, client: TestClient, pushes: FakePushOutbox
) -> None:
    sam = person(app, "sam")
    frank = person(app, "frank", Role.ADMIN, requester=False)
    gone = users_phone(frank, "https://push.example.com/gone")

    for status in (404, 410):
        pushes.answer(status)
        submitted(sam, title=TITLE)
        assert pushed(app, pushes) == []
        attempts = pushes.attempts
        submitted(sam, title="Again")
        pushed(app, pushes)
        # Nothing more is tried for the dropped phone.
        assert pushes.attempts == attempts
        register_phone(app, gone)


def test_a_notification_that_cant_be_built_is_logged_by_type_and_dropped(
    app: FastAPI, client: TestClient, caplog: pytest.LogCaptureFixture
) -> None:
    def build() -> list[Notification]:
        raise RuntimeError("secret detail")

    with app.state.session_factory() as session:
        app.state.notifier.send(session, build)

    assert "unexpected RuntimeError" in caplog.text
    assert "secret detail" not in caplog.text
