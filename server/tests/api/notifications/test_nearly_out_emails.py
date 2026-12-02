"""Nearly out emails: everyone with an address who chose Nearly out by email (off by default)
is emailed when a spool goes from not nearly out to nearly out: Open, in an AMS, at or below
its product's cutoff. After that, nothing more about the spool for 24 hours, however its
reading moves. Almost gone (also off by default) follows the same rules at the product's
almost-gone %, and a spool that drops past both levels at once is told only Almost gone.
The tests feed AMS reports and run the poll between them, on the poll's clock."""

from collections.abc import Iterator
from contextlib import contextmanager
from datetime import UTC, datetime, timedelta

import pytest
from api_helpers import ADMIN_TOKEN, BASE_URL, CSRF, LAN_CLIENT, admin, signed_in
from email_helpers import email_on, notify, sent
from fake_outbox import FakeOutbox, html_of, text_of
from fastapi import FastAPI
from fastapi.testclient import TestClient
from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.config import Settings
from rollcall.db.models import Printer, Spool
from rollcall.domain.enums import Role
from rollcall.main import create_app
from rollcall.printer.report import TrayReport
from rollcall.services.ams import ingest

API = "/api/v1"
ACCOUNT = f"{API}/auth/me"
FOOTER = "You can change these on your Account page."
NEARLY_OUT_OFF = {"kind": "nearly_out", "channel": "email", "on": False, "default": True}
ALMOST_GONE_OFF = {"kind": "almost_gone", "channel": "email", "on": False, "default": True}
ALMOST_GONE_PHONE = {"kind": "almost_gone", "channel": "phone", "on": True, "default": True}
BLACK = "A1B2C3D4E5F60718293A4B5C6D7E8F90"
WHITE = "0F1E2D3C4B5A69788796A5B4C3D2E1F0"
COLORS = {BLACK: ("000000FF", "Black PLA Basic"), WHITE: ("FFFFFFFF", "White PLA Basic")}
T0 = datetime(2026, 11, 1, 9, 0, tzinfo=UTC)
DAY = timedelta(hours=24)


class FakeClock:
    """The poll's clock, moved on by the test."""

    def __init__(self) -> None:
        self.now = T0

    def __call__(self) -> datetime:
        return self.now

    def advance(self, by: timedelta) -> None:
        self.now += by


@pytest.fixture
def clock() -> FakeClock:
    return FakeClock()


@pytest.fixture
def app(db_url: str, outbox: FakeOutbox, clock: FakeClock) -> FastAPI:
    return _server(db_url, outbox, clock)


def _server(db_url: str, outbox: FakeOutbox, clock: FakeClock) -> FastAPI:
    settings = Settings(database_url=db_url, admin_token=ADMIN_TOKEN, _env_file=None)
    return create_app(settings, mail_transport=outbox, poll_clock=clock)


@contextmanager
def _restarted(db_url: str, outbox: FakeOutbox, clock: FakeClock) -> Iterator[FastAPI]:
    """The server started again on the same database: a new poll."""
    restarted = _server(db_url, outbox, clock)
    with TestClient(restarted, base_url=BASE_URL, client=LAN_CLIENT):
        yield restarted


def _person(app: FastAPI, username: str, role: Role = Role.VIEWER) -> TestClient:
    """A signed-in user with an address."""
    user = signed_in(app, role, username=username)
    user.patch(ACCOUNT, json={"email": f"{username}@example.com"}, headers=CSRF)
    return user


def _tray(slot: int, uid: str, pct: int) -> TrayReport:
    """A spool in slot `slot` (0-based) of the first AMS, at `pct` remaining."""
    return TrayReport(0, slot, uid, "GFA00", "PLA", "PLA Basic", COLORS[uid][0], pct)


def _ams(session: Session, client: TestClient, *trays: TrayReport, printer: str = "P1S") -> None:
    """The printer's AMS reports the trays (and nothing else loaded). A spool seen for the
    first time gets its product's name, as someone would after the AMS made it."""
    found = session.scalar(select(Printer).where(Printer.name == printer))
    if found is None:
        found = Printer(name=printer, serial=f"01P00A00000{printer}", host="192.168.1.40")
        session.add(found)
    ingest(session, found, list(trays), T0)
    session.commit()
    for tray in (t for t in trays if t.tray_uuid is not None):
        product = _spool(session, tray.tray_uuid).product
        name = COLORS[tray.tray_uuid][1]
        if product.display_name != name:
            response = client.patch(
                f"{API}/products/{product.id}", json={"display_name": name}, headers=admin()
            )
            assert response.status_code == 200, response.text


def _spool(session: Session, uid: str) -> Spool:
    session.expire_all()
    spool = session.scalar(select(Spool).where(Spool.tray_uid == uid))
    assert spool is not None
    return spool


def _poll(app: FastAPI) -> None:
    """One run of the database poll, as the server makes every few seconds."""
    app.state.poll.step()


def _started(app: FastAPI, outbox: FakeOutbox) -> None:
    """The first poll: it only records where things stand. The server's own poll may have
    looked first, so whatever that sent is cleared."""
    _poll(app)
    sent(app, outbox)


def test_everyone_can_choose_nearly_out_and_it_is_off_by_default(
    app: FastAPI, client: TestClient
) -> None:
    for role in Role:
        me = signed_in(app, role).get(ACCOUNT).json()

        assert NEARLY_OUT_OFF in me["notifications"], role


def test_everyone_can_choose_almost_gone_by_phone_and_email_is_off_by_default(
    app: FastAPI, client: TestClient
) -> None:
    for role in Role:
        me = signed_in(app, role).get(ACCOUNT).json()

        kinds = [s["kind"] for s in me["notifications"] if s["channel"] == "email"]
        assert kinds[kinds.index("nearly_out") + 1] == "almost_gone", role
        assert ALMOST_GONE_OFF in me["notifications"], role
        assert ALMOST_GONE_PHONE in me["notifications"], role


def test_one_email_when_a_spool_in_the_ams_becomes_nearly_out(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(1, BLACK, 60))
    _started(app, outbox)

    _ams(session, client, _tray(1, BLACK, 15))
    _poll(app)

    [message] = sent(app, outbox)
    spool_id = _spool(session, BLACK).id
    assert message["To"] == "sam@example.com"
    assert message["Subject"] == "Nearly out: Black PLA Basic in AMS 1, slot 2 on P1S"
    link = f"https://rollcall.example.com/spools/{spool_id}"
    assert text_of(message) == (
        "Black PLA Basic in AMS 1, slot 2 on P1S has about 15% left.\n\n"
        f"Open the spool: {link}\n\n{FOOTER}\n"
    )
    assert f'<a href="{link}">Open the spool</a>' in html_of(message)


def test_one_almost_gone_email_when_a_nearly_out_spool_becomes_almost_gone(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "almost_gone", True)
    _ams(session, client, _tray(1, BLACK, 9))
    _started(app, outbox)

    _ams(session, client, _tray(1, BLACK, 5))
    _poll(app)

    [message] = sent(app, outbox)
    spool_id = _spool(session, BLACK).id
    assert message["To"] == "sam@example.com"
    assert message["Subject"] == "Almost gone: Black PLA Basic in AMS 1, slot 2 on P1S"
    link = f"https://rollcall.example.com/spools/{spool_id}"
    assert text_of(message) == (
        "Black PLA Basic in AMS 1, slot 2 on P1S has about 5% left and will soon run out.\n\n"
        f"Open the spool: {link}\n\n{FOOTER}\n"
    )
    assert f'<a href="{link}">Open the spool</a>' in html_of(message)


def test_one_email_however_the_reading_moves_across_the_cutoff(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 20))
    _started(app, outbox)

    emails = []
    for pct in (16, 14, 17, 12, 16, 14):
        clock.advance(timedelta(minutes=20))
        _ams(session, client, _tray(0, BLACK, pct))
        _poll(app)
        emails += sent(app, outbox)

    [message] = emails
    assert text_of(message).startswith("Black PLA Basic in AMS 1, slot 1 on P1S has about 14%")


def test_another_email_on_a_new_crossing_more_than_24_hours_after_the_last(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 40))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 14))
    _poll(app)
    assert len(sent(app, outbox)) == 1
    _ams(session, client, _tray(0, BLACK, 16))
    _poll(app)

    clock.advance(DAY)  # 24 hours exactly: still quiet
    _ams(session, client, _tray(0, BLACK, 13))
    _poll(app)
    assert sent(app, outbox) == []
    _ams(session, client, _tray(0, BLACK, 16))
    _poll(app)
    clock.advance(timedelta(seconds=1))
    _ams(session, client, _tray(0, BLACK, 12))
    _poll(app)

    [message] = sent(app, outbox)
    assert text_of(message).startswith("Black PLA Basic in AMS 1, slot 1 on P1S has about 12%")


def test_nothing_more_while_it_stays_nearly_out_past_24_hours(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 40))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 12))
    _poll(app)
    assert len(sent(app, outbox)) == 1

    for pct in (10, 14, 8):
        clock.advance(DAY)
        _ams(session, client, _tray(0, BLACK, pct))
        _poll(app)

    assert sent(app, outbox) == []


def test_loading_it_again_within_24_hours_sends_nothing(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 40))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 10))
    _poll(app)
    assert len(sent(app, outbox)) == 1

    for slot, printer in ((0, "P1S"), (2, "P1S"), (1, "X1C")):  # the same slot, then others
        clock.advance(timedelta(hours=7))
        _ams(session, client, TrayReport(0, 0))  # taken out: its remaining % stays on the spool
        _ams(session, client, TrayReport(0, 2))
        _poll(app)
        _ams(session, client, _tray(slot, BLACK, 10), printer=printer)
        _poll(app)

    assert sent(app, outbox) == []


def test_nothing_on_the_first_poll_after_a_restart(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    session: Session,
    clock: FakeClock,
    db_url: str,
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 60))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 10))  # nearly out while the server is down

    with _restarted(db_url, outbox, clock) as restarted:
        _poll(restarted)
        _poll(restarted)

        assert sent(restarted, outbox) == []


def test_nothing_after_a_restart_within_24_hours_about_a_spool_already_told(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    session: Session,
    clock: FakeClock,
    db_url: str,
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 40))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 10))
    _poll(app)
    assert len(sent(app, outbox)) == 1
    _ams(session, client, _tray(0, BLACK, 20))  # back up while the server is down

    clock.advance(timedelta(hours=23))
    with _restarted(db_url, outbox, clock) as restarted:
        _poll(restarted)  # the first poll: only records where things stand
        _ams(session, client, _tray(0, BLACK, 11))
        _poll(restarted)

        assert sent(restarted, outbox) == []


def test_a_change_to_the_products_cutoff_follows_the_same_rule(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 18))
    _started(app, outbox)
    product = f"{API}/products/{_spool(session, BLACK).product_id}"

    def cutoff(pct: int) -> None:
        response = client.patch(product, json={"nearly_out_pct": pct}, headers=admin())
        assert response.status_code == 200, response.text
        _poll(app)

    cutoff(20)  # 18% is now nearly out
    assert len(sent(app, outbox)) == 1
    cutoff(15)
    cutoff(20)  # within 24 hours: nothing
    assert sent(app, outbox) == []

    cutoff(15)
    clock.advance(DAY + timedelta(seconds=1))
    cutoff(20)

    [message] = sent(app, outbox)
    assert text_of(message).startswith("Black PLA Basic in AMS 1, slot 1 on P1S has about 18%")


def test_each_spool_and_each_person_gets_their_own_email(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session
) -> None:
    email_on(client)
    for name, role in (("sam", Role.VIEWER), ("eve", Role.EDITOR)):
        notify(_person(app, name, role), "nearly_out", True)
    _person(app, "mia")  # left at the default: off
    _ams(session, client, _tray(0, BLACK, 50))
    _ams(session, client, _tray(3, WHITE, 50), printer="X1C")
    _started(app, outbox)

    _ams(session, client, _tray(0, BLACK, 8))  # above its almost-gone % of 5
    _ams(session, client, _tray(3, WHITE, 15), printer="X1C")
    _poll(app)

    assert sorted((m["To"], m["Subject"]) for m in sent(app, outbox)) == [
        (f"{name}@example.com", subject)
        for name in ("eve", "sam")
        for subject in (
            "Nearly out: Black PLA Basic in AMS 1, slot 1 on P1S",
            "Nearly out: White PLA Basic in AMS 1, slot 4 on X1C",
        )
    ]


def test_no_link_without_a_public_url(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session
) -> None:
    email_on(client, public_url="")
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 50))
    _started(app, outbox)

    _ams(session, client, _tray(0, BLACK, 15))
    _poll(app)

    [message] = sent(app, outbox)
    assert text_of(message) == (
        f"Black PLA Basic in AMS 1, slot 1 on P1S has about 15% left.\n\n{FOOTER}\n"
    )
    assert "http" not in html_of(message)


def _sam_hears_both(app: FastAPI) -> None:
    sam = _person(app, "sam")
    notify(sam, "nearly_out", True)
    notify(sam, "almost_gone", True)


def _subjects(app: FastAPI, outbox: FakeOutbox) -> list[str]:
    return [m["Subject"] for m in sent(app, outbox)]


ALMOST_GONE = "Almost gone: Black PLA Basic in AMS 1, slot 1 on P1S"
NEARLY_OUT = "Nearly out: Black PLA Basic in AMS 1, slot 1 on P1S"


def test_one_almost_gone_however_the_reading_moves_across_its_pct(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 8))  # already nearly out
    _started(app, outbox)

    subjects = []
    for pct in (6, 4, 7, 3, 6, 4):
        clock.advance(timedelta(minutes=20))
        _ams(session, client, _tray(0, BLACK, pct))
        _poll(app)
        subjects += _subjects(app, outbox)

    assert subjects == [ALMOST_GONE]


def test_another_almost_gone_on_a_new_crossing_more_than_24_hours_after_the_last(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 8))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 4))
    _poll(app)
    assert _subjects(app, outbox) == [ALMOST_GONE]
    _ams(session, client, _tray(0, BLACK, 7))
    _poll(app)

    clock.advance(DAY)  # 24 hours exactly: still quiet
    _ams(session, client, _tray(0, BLACK, 4))
    _poll(app)
    assert sent(app, outbox) == []
    _ams(session, client, _tray(0, BLACK, 7))
    _poll(app)
    clock.advance(timedelta(seconds=1))
    _ams(session, client, _tray(0, BLACK, 3))
    _poll(app)

    [message] = sent(app, outbox)
    assert message["Subject"] == ALMOST_GONE
    assert text_of(message).startswith("Black PLA Basic in AMS 1, slot 1 on P1S has about 3%")


def test_nothing_more_while_it_stays_almost_gone_past_24_hours(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 8))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 5))
    _poll(app)
    assert _subjects(app, outbox) == [ALMOST_GONE]

    for pct in (4, 2, 3):
        clock.advance(DAY)
        _ams(session, client, _tray(0, BLACK, pct))
        _poll(app)

    assert sent(app, outbox) == []


def test_dropping_past_both_levels_sends_only_almost_gone_and_no_late_nearly_out(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 40))
    _started(app, outbox)

    _ams(session, client, _tray(0, BLACK, 4))
    _poll(app)
    assert _subjects(app, outbox) == [ALMOST_GONE]

    for pct in (16, 14, 17, 12):  # back up and down through 15
        clock.advance(timedelta(hours=5))
        _ams(session, client, _tray(0, BLACK, pct))
        _poll(app)

    assert sent(app, outbox) == []


def test_loading_an_almost_gone_spool_again_within_24_hours_sends_nothing(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 40))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 4))
    _poll(app)
    assert _subjects(app, outbox) == [ALMOST_GONE]

    for slot, printer in ((0, "P1S"), (2, "P1S"), (1, "X1C")):  # the same slot, then others
        clock.advance(timedelta(hours=7))
        _ams(session, client, TrayReport(0, 0))  # taken out: its remaining % stays on the spool
        _ams(session, client, TrayReport(0, 2))
        _poll(app)
        _ams(session, client, _tray(slot, BLACK, 4), printer=printer)
        _poll(app)

    assert sent(app, outbox) == []


def test_no_almost_gone_on_the_first_poll_after_a_restart(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    session: Session,
    clock: FakeClock,
    db_url: str,
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 8))  # already nearly out
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 4))  # almost gone while the server is down

    with _restarted(db_url, outbox, clock) as restarted:
        _poll(restarted)
        _poll(restarted)

        assert sent(restarted, outbox) == []


def test_nothing_after_a_restart_within_24_hours_about_a_spool_already_almost_gone(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    session: Session,
    clock: FakeClock,
    db_url: str,
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 40))
    _started(app, outbox)
    _ams(session, client, _tray(0, BLACK, 4))
    _poll(app)
    assert _subjects(app, outbox) == [ALMOST_GONE]
    _ams(session, client, _tray(0, BLACK, 20))  # back up while the server is down

    clock.advance(timedelta(hours=23))
    with _restarted(db_url, outbox, clock) as restarted:
        _poll(restarted)  # the first poll: only records where things stand
        _ams(session, client, _tray(0, BLACK, 3))
        _poll(restarted)

        assert sent(restarted, outbox) == []


def test_a_change_to_the_products_almost_gone_pct_follows_the_same_rule(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session, clock: FakeClock
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 8))
    _started(app, outbox)
    product = f"{API}/products/{_spool(session, BLACK).product_id}"

    def almost_gone_pct(pct: int) -> None:
        response = client.patch(product, json={"almost_gone_pct": pct}, headers=admin())
        assert response.status_code == 200, response.text
        _poll(app)

    almost_gone_pct(10)  # 8% is now almost gone
    assert _subjects(app, outbox) == [ALMOST_GONE]
    almost_gone_pct(5)
    almost_gone_pct(10)  # within 24 hours: nothing
    assert sent(app, outbox) == []

    almost_gone_pct(5)
    clock.advance(DAY + timedelta(seconds=1))
    almost_gone_pct(10)

    assert _subjects(app, outbox) == [ALMOST_GONE]


def test_an_almost_gone_pct_of_0_sends_no_almost_gone_and_nearly_out_still_works(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session
) -> None:
    email_on(client)
    _sam_hears_both(app)
    _ams(session, client, _tray(0, BLACK, 40))
    product = f"{API}/products/{_spool(session, BLACK).product_id}"
    response = client.patch(product, json={"almost_gone_pct": 0}, headers=admin())
    assert response.status_code == 200, response.text
    _started(app, outbox)

    _ams(session, client, _tray(0, BLACK, 0))
    _poll(app)

    assert _subjects(app, outbox) == [NEARLY_OUT]


def test_nothing_while_email_is_off(
    app: FastAPI, client: TestClient, outbox: FakeOutbox, session: Session
) -> None:
    notify(_person(app, "sam"), "nearly_out", True)
    _ams(session, client, _tray(0, BLACK, 50))
    _poll(app)

    _ams(session, client, _tray(0, BLACK, 15))
    _poll(app)

    email_on(client)  # So the check below can see what was sent.
    assert sent(app, outbox) == []
