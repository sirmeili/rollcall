import logging
from collections.abc import Collection
from datetime import UTC, datetime
from typing import Any

import pytest
from pydantic import SecretStr
from sqlalchemy import Engine
from sqlalchemy.orm import Session, sessionmaker

from rollcall.app_settings.crypto import SecretBox
from rollcall.app_settings.store import SettingsStore
from rollcall.config import Settings
from rollcall.db.engine import create_session_factory
from rollcall.db.models import Printer
from rollcall.db.print_job_models import PrintJob
from rollcall.domain.enums import Priority, RequestStatus
from rollcall.ha.link import HomeAssistantLink, ha_config
from rollcall.services.job_requests import JobRequest, RequestProgress

TOKEN = "ha-token-value-1234"  # noqa: S105 - test value


@pytest.fixture
def sessions(engine: Engine) -> sessionmaker[Session]:
    return create_session_factory(engine)


def make_store(sessions: sessionmaker[Session], **env: Any) -> SettingsStore:
    settings = Settings(database_url="sqlite://", _env_file=None, **env)
    return SettingsStore(settings, sessions, SecretBox(bytes(range(32))))


class Fake:
    """Stands in for HaPublisher or HaEventSender."""

    def __init__(self, *args: Any) -> None:
        self.args = args
        self.calls: list[str] = []
        self.changes: list[Any] = []

    def changed(self, session: Session, changes: Any) -> None:
        self.changes.append(changes)

    def start(self) -> None:
        self.calls.append("start")

    def stop(self) -> None:
        self.calls.append("stop")


def test_uses_env_values_until_some_are_saved(sessions: sessionmaker[Session]) -> None:
    store = make_store(
        sessions,
        mqtt_url="mqtt://broker:1883",
        mqtt_user="ha",
        mqtt_password=SecretStr("pw"),
        ha_url="http://ha:8123",
        ha_token=SecretStr(TOKEN),
    )

    config = ha_config(store)
    assert config.broker is not None
    assert (config.broker.host, config.broker.port, config.broker.username) == (
        "broker",
        1883,
        "ha",
    )
    assert config.prefix == "homeassistant"
    assert config.rest is not None and config.rest.url == "http://ha:8123"

    store.save({"mqtt_url": "", "ha_discovery_prefix": "ha2"})
    config = ha_config(store)
    assert config.broker is None
    assert config.prefix == "ha2"


def test_entered_values_go_on_top_for_a_test(sessions: sessionmaker[Session]) -> None:
    store = make_store(sessions, ha_url="http://ha:8123", ha_token=SecretStr(TOKEN))

    blank_secret = ha_config(store, {"ha_url": "http://other:8123", "ha_token": ""})
    assert blank_secret.rest is not None
    assert blank_secret.rest.url == "http://other:8123"
    assert blank_secret.rest.token.get_secret_value() == TOKEN  # blank: the saved one

    assert ha_config(store, {"ha_url": ""}).rest is None
    assert ha_config(store, cleared=["ha_token"]).rest is None
    assert ha_config(store, {"ha_token": "new"}).rest.token.get_secret_value() == "new"  # type: ignore[union-attr]


class BadStore:
    """Values that the settings checks would refuse, as an old database might hold."""

    def text(self, key: str) -> str | None:
        return {"mqtt_url": "ftp://x", "ha_url": "ftp://x", "ha_token": "t"}.get(key)


def test_unusable_values_turn_the_link_off(caplog: pytest.LogCaptureFixture) -> None:
    caplog.set_level(logging.WARNING)
    config = ha_config(BadStore())  # type: ignore[arg-type]
    assert config.broker is None
    assert config.rest is None
    assert "ftp://x" not in caplog.text


def test_reload_restarts_both_links_with_new_settings(sessions: sessionmaker[Session]) -> None:
    store = make_store(sessions)
    link = HomeAssistantLink(store, sessions, publisher_factory=Fake, sender_factory=Fake)

    link.start()
    first_publisher, first_sender = link.publisher, link.sender
    assert first_publisher.args[0] is None  # type: ignore[union-attr]
    assert first_sender.args[0] is None  # type: ignore[union-attr]

    store.save({"mqtt_url": "mqtt://broker:1883", "ha_url": "http://ha:8123", "ha_token": TOKEN})
    link.reload()

    assert first_publisher.calls == ["start", "stop"]  # type: ignore[union-attr]
    assert first_sender.calls == ["start", "stop"]  # type: ignore[union-attr]
    assert link.publisher.args[0].host == "broker"  # type: ignore[union-attr]
    assert link.sender.args[0].url == "http://ha:8123"  # type: ignore[union-attr]
    assert link.publisher.calls == ["start"]  # type: ignore[union-attr]

    link.stop()
    assert link.publisher.calls == ["start", "stop"]  # type: ignore[union-attr]


def test_what_the_poll_saw_goes_to_the_sender_in_use(sessions: sessionmaker[Session]) -> None:
    link = HomeAssistantLink(make_store(sessions), sessions, sender_factory=Fake)
    link.changed(None, "before starting")  # type: ignore[arg-type]
    link.start()
    first = link.sender
    link.changed(None, "first")  # type: ignore[arg-type]

    link.reload()
    link.changed(None, "second")  # type: ignore[arg-type]
    link.stop()

    assert first.changes == ["first"]  # type: ignore[union-attr]
    assert link.sender.changes == ["second"]  # type: ignore[union-attr]


def test_stopping_before_starting_is_harmless(sessions: sessionmaker[Session]) -> None:
    HomeAssistantLink(make_store(sessions), sessions).stop()


class EveryJobIsTheLamp:
    """Stands in for Print Requests' reader: every job belongs to request 12."""

    def next_to_print(self, session: Session, printer_ids: Collection[int]) -> dict:
        return {}

    def linked(self, session: Session, job_ids: Collection[int]) -> dict[int, JobRequest]:
        lamp = JobRequest(
            12,
            "Lithophane lamp shade",
            RequestProgress(0, 0, 2),
            "sam",
            Priority.NORMAL,
            RequestStatus.PRINTING,
        )
        return dict.fromkeys(job_ids, lamp)


def test_the_publisher_reads_requests_through_the_wired_reader(
    sessions: sessionmaker[Session],
) -> None:
    store = make_store(sessions, public_url="https://rollcall.example")
    link = HomeAssistantLink(
        store, sessions, publisher_factory=Fake, job_requests=EveryJobIsTheLamp()
    )
    with sessions() as session:
        printer = Printer(name="P1S", serial="01P00A000000001", host="192.168.1.40")
        session.add(printer)
        session.flush()
        session.add(
            PrintJob(
                printer_id=printer.id,
                printer_name="P1S",
                task_id="2000000001",
                started_at=datetime(2026, 11, 29, 9, 0, tzinfo=UTC),
            )
        )
        session.commit()

    link.start()
    read = link.publisher.args[3]  # type: ignore[union-attr]
    with sessions() as session:
        printing = read(session).printers

    assert [(p.printer_name, p.request.title, p.url) for p in printing] == [
        ("P1S", "Lithophane lamp shade", "https://rollcall.example/requests/12")
    ]
