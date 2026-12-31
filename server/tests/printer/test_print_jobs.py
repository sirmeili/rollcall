"""Print jobs from the printer's reports (#352): the captured P1S report sequences fed, in
order, through the printer link's report handler against a real database.

The captures' tray UIDs were redacted, so each is replaced with a hex UID made from it:
the AMS then tracks the spools as it would a real printer's.
"""

import hashlib
import json
import re
from datetime import UTC, datetime, timedelta
from pathlib import Path

import pytest
from sqlalchemy import Engine, select
from sqlalchemy.orm import Session, selectinload, sessionmaker

from rollcall.config import PrinterConfig
from rollcall.db.engine import create_session_factory
from rollcall.db.models import Printer, Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import PrintJobResult
from rollcall.printer.link import PrinterLink

REPORTS = Path(__file__).parent / "reports"
T0 = datetime(2026, 11, 29, 9, 0, tzinfo=UTC)
CONFIG = PrinterConfig(
    name="P1S", host="192.168.1.40", port=8883, serial="01P00A000000001", access_code="x" * 8
)
REDACTED_UID = re.compile(r'"tray_uuid": "(redacted-[0-9a-f]+)"')
# The jobs in the captures (their task IDs) and the job name the redaction gave them.
PAUSED_TASK = "1503548827"
STOPPED_TASK = "1503592344"
PAUSED_NAME = "redacted-bbae3bb6ea8c"
STOPPED_NAME = "redacted-33ea2e24f46c"


def hex_uid(redacted: str) -> str:
    return hashlib.md5(redacted.encode(), usedforsecurity=False).hexdigest().upper()


def capture(name: str) -> list[str]:
    """The capture's reports, one per line, with real-looking tray UIDs."""
    lines = (REPORTS / f"{name}.jsonl").read_text(encoding="utf-8").splitlines()
    return [
        REDACTED_UID.sub(lambda m: f'"tray_uuid": "{hex_uid(m.group(1))}"', line)
        for line in lines
        if line.strip()
    ]


def state_of(line: str) -> str | None:
    return json.loads(line)["print"].get("gcode_state")


class Feed:
    """The printer link's report handler, a second of the link's clock per report."""

    def __init__(self, sessions: sessionmaker[Session], printer_id: int) -> None:
        self.sessions = sessions
        self.now = T0
        self.link = PrinterLink(CONFIG, printer_id, sessions, clock=lambda: self.now)

    def play(self, lines: list[str]) -> None:
        for line in lines:
            self.now += timedelta(seconds=1)
            self.link.handle(line)

    def jobs(self) -> list[PrintJob]:
        """The print jobs, newest first, with their slots and those slots' spools."""
        query = (
            select(PrintJob)
            .options(selectinload(PrintJob.slots).selectinload(PrintJobSlot.spool))
            .order_by(PrintJob.started_at.desc(), PrintJob.id.desc())
        )
        with self.sessions() as session:
            return list(session.scalars(query))

    def spool_for(self, redacted_uid: str) -> int:
        with self.sessions() as session:
            return session.scalars(
                select(Spool.id).where(Spool.tray_uid == hex_uid(redacted_uid))
            ).one()


@pytest.fixture
def sessions(engine: Engine) -> sessionmaker[Session]:
    return create_session_factory(engine)


@pytest.fixture
def printer_id(sessions: sessionmaker[Session]) -> int:
    with sessions() as session:
        printer = Printer(name="P1S", serial=CONFIG.serial, host=CONFIG.host, port=CONFIG.port)
        session.add(printer)
        session.commit()
        return printer.id


@pytest.fixture
def feed(sessions: sessionmaker[Session], printer_id: int) -> Feed:
    return Feed(sessions, printer_id)


PAUSED = capture("p1s-print-paused")
STOPPED = capture("p1s-print-stopped")
# The first report of each capture's own job: PREPARE, after the start command.
PAUSED_START = next(i for i, line in enumerate(PAUSED) if state_of(line) == "PREPARE")
STOPPED_START = next(i for i, line in enumerate(STOPPED) if state_of(line) == "PREPARE")
PAUSED_FINISH = next(
    i for i, line in enumerate(PAUSED) if i > PAUSED_START and state_of(line) == "FINISH"
)
STOPPED_FAIL = next(i for i, line in enumerate(STOPPED) if state_of(line) == "FAILED")


def test_a_finished_job_is_recorded_start_to_end(feed: Feed, printer_id: int) -> None:
    feed.play(PAUSED)

    [job] = feed.jobs()
    assert job.printer_id == printer_id
    assert job.printer_name == "P1S"
    assert job.name == PAUSED_NAME
    # A second per report: the first report is at T0 + 1 s.
    assert job.started_at == T0 + timedelta(seconds=PAUSED_START + 1)
    assert job.ended_at == T0 + timedelta(seconds=PAUSED_FINISH + 1)
    assert job.result is PrintJobResult.FINISHED


def test_a_job_is_recorded_from_its_first_report_and_has_no_end_while_it_runs(
    feed: Feed,
) -> None:
    feed.play(PAUSED[: PAUSED_START + 1])

    [job] = feed.jobs()
    assert job.started_at == T0 + timedelta(seconds=PAUSED_START + 1)
    assert (job.ended_at, job.result) == (None, None)


def test_the_finished_job_a_capture_begins_on_is_not_recorded(feed: Feed) -> None:
    """Both captures begin on the previous job's FINISH: a job only seen ended is not one
    RollCall saw running."""
    feed.play(PAUSED[:PAUSED_START])

    assert feed.jobs() == []


def test_a_job_stopped_at_the_printer_is_failed(feed: Feed) -> None:
    feed.play(STOPPED)

    [job] = feed.jobs()
    assert job.name == STOPPED_NAME
    assert job.ended_at == T0 + timedelta(seconds=STOPPED_FAIL + 1)
    assert job.result is PrintJobResult.FAILED


def test_pausing_changes_only_the_live_state(feed: Feed) -> None:
    pause = next(i for i, line in enumerate(PAUSED) if state_of(line) == "PAUSE")
    feed.play(PAUSED[: pause + 1])
    [before] = feed.jobs()
    assert feed.link.job is not None and feed.link.job.state == "paused"

    feed.play(PAUSED[pause + 1 : pause + 3])

    [after] = feed.jobs()
    assert (after.id, after.started_at, after.ended_at, after.result) == (
        before.id,
        before.started_at,
        None,
        None,
    )
    assert feed.link.job is not None and feed.link.job.state == "printing"


def test_the_slots_a_job_used_are_resolved_to_the_spools_loaded_there(feed: Feed) -> None:
    feed.play(PAUSED)

    [job] = feed.jobs()
    assert [(s.ams_index, s.tray_index) for s in job.slots] == [(0, 0)]
    assert job.slots[0].spool_id == feed.spool_for("redacted-29d0bfe171c7")


def test_two_jobs_in_a_row_are_two_jobs(feed: Feed) -> None:
    feed.play(PAUSED)
    feed.play(STOPPED)

    newest, oldest = feed.jobs()
    assert (newest.task_id, newest.result) == (STOPPED_TASK, PrintJobResult.FAILED)
    assert (oldest.task_id, oldest.result) == (PAUSED_TASK, PrintJobResult.FINISHED)


def test_a_job_replaced_without_an_end_is_end_not_seen(feed: Feed) -> None:
    """The link missed the paused job's end: the next reports are the next job's start."""
    middle = PAUSED_START + 30
    feed.play(PAUSED[:middle])
    replaced_at = feed.now + timedelta(seconds=1)
    feed.play(STOPPED[STOPPED_START - 1 :])

    newest, oldest = feed.jobs()
    assert (oldest.task_id, oldest.result) == (PAUSED_TASK, PrintJobResult.END_NOT_SEEN)
    assert oldest.ended_at is not None and oldest.ended_at >= replaced_at
    assert (newest.task_id, newest.result) == (STOPPED_TASK, PrintJobResult.FAILED)


def test_a_job_that_ended_while_the_link_was_down_ends_on_reconnect(
    sessions: sessionmaker[Session], printer_id: int
) -> None:
    """The server restarts mid-print and the job finishes before it reconnects. Bambu keeps
    reporting FINISH, so the first full report after reconnecting closes the job, at that
    time."""
    before = Feed(sessions, printer_id)
    before.play(PAUSED[: PAUSED_START + 30])

    after = Feed(sessions, printer_id)
    after.now = before.now + timedelta(hours=1)
    full_finish = PAUSED_FINISH + 1  # the full report after FINISH
    after.play(PAUSED[full_finish:])

    [job] = after.jobs()
    assert job.result is PrintJobResult.FINISHED
    assert job.ended_at == before.now + timedelta(hours=1, seconds=1)


def test_a_job_seen_again_after_a_reconnect_is_the_same_job(
    sessions: sessionmaker[Session], printer_id: int
) -> None:
    before = Feed(sessions, printer_id)
    before.play(PAUSED[: PAUSED_START + 30])
    after = Feed(sessions, printer_id)
    after.now = before.now + timedelta(minutes=2)
    after.play(PAUSED[PAUSED_START + 30 :])

    [job] = after.jobs()
    assert job.started_at == T0 + timedelta(seconds=PAUSED_START + 1)
    assert job.result is PrintJobResult.FINISHED


def test_removing_a_printer_keeps_its_jobs_with_its_name(
    feed: Feed, sessions: sessionmaker[Session], printer_id: int
) -> None:
    feed.play(PAUSED)
    with sessions() as session:
        session.delete(session.get_one(Printer, printer_id))
        session.commit()

    [job] = feed.jobs()
    assert (job.printer_id, job.printer_name) == (None, "P1S")


def test_the_live_state_follows_the_reports(feed: Feed) -> None:
    layer_18 = next(
        i for i, line in enumerate(PAUSED) if json.loads(line)["print"].get("layer_num") == 18
    )
    feed.play(PAUSED[: layer_18 + 1])

    live = feed.link.job
    assert live is not None
    assert (live.state, live.name, live.task_id) == ("printing", PAUSED_NAME, PAUSED_TASK)
    assert (live.layer, live.total_layers, live.percent) == (18, 40, 78)
    assert live.remaining_minutes == 2
    assert live.slot == (0, 0)


def test_progress_is_not_shown_before_the_first_layer(feed: Feed) -> None:
    """The printer's percent climbs to 60 before layer 1, and keeps the last job's 100
    while preparing."""
    feed.play(PAUSED[: PAUSED_START + 1])
    assert feed.link.job is not None
    assert (feed.link.job.state, feed.link.job.percent) == ("preparing", None)

    layer_1 = next(
        i for i, line in enumerate(PAUSED) if json.loads(line)["print"].get("layer_num") == 1
    )
    feed.play(PAUSED[PAUSED_START + 1 : layer_1])
    assert (feed.link.job.state, feed.link.job.percent) == ("printing", None)

    feed.play(PAUSED[layer_1 : layer_1 + 1])
    assert feed.link.job.percent == 62
