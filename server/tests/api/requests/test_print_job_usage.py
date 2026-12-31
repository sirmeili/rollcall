"""What each print job used (#356): the captured P1S prints fed through the printer link's
report handler, with Print Requests wired into the app's sessions as at start (ADR-0020).
Correcting it by hand, and linking, unlinking and correcting a job afterwards, are the Rust
front door's (`server-rs/tests/print_job_fixes.rs`).

The AMS reports remaining % in whole percent, and both captures stayed at 78 %, so a drop
is made by editing slot 1's `remain` in the reports after the job has started using it.
"""

import hashlib
from typing import Any

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import (
    FAILED_ENDING,
    FAILED_UNTIL_RUNNING,
    Feed,
    add_printer,
    finished_print,
    marked,
    queued,
    read,
)
from request_helpers import person
from sqlalchemy import select

from rollcall.db.models import Product, Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import Role, SpoolState
from rollcall.services import job_usage

# Slot 1 in both captures: a gray PLA Basic roll at 78 %.
SLOT_1 = '"id": "0", "state": 3, "remain": 78'
SLOT_1_UID = "redacted-29d0bfe171c7"
# The redaction gave the same roll another UID in the stopped capture.
STOPPED_SLOT_1_UID = "redacted-014494ecc208"
GRAY = "8E9089FF"


def _hex_uid(redacted: str) -> str:
    return hashlib.md5(redacted.encode(), usedforsecurity=False).hexdigest().upper()


def remain(lines: list[str], pct: int) -> list[str]:
    """The reports with slot 1's remaining % set to `pct` (-1: the AMS doesn't know)."""
    return [line.replace(SLOT_1, f'"id": "0", "state": 3, "remain": {pct}') for line in lines]


def dropping(task: str, to_pct: int) -> list[str]:
    """The finished capture as a job of its own, with slot 1 at `to_pct` from halfway on,
    long after the job started using it."""
    start, end = finished_print(task)
    half = len(end) // 2
    return [*start, *end[:half], *remain(end[half:], to_pct)]


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


@pytest.fixture
def p1s(app: FastAPI) -> Feed:
    serial = "01P00A000000001"
    return Feed(app, add_printer(app, "P1S", serial), "P1S", serial)


@pytest.fixture
def gray(app: FastAPI, client: TestClient) -> int:
    """The product the AMS matches slot 1's roll to: Bambu's gray PLA Basic."""
    with app.state.session_factory() as session:
        product = Product(
            material_id="GFA00", filament_type="PLA", color_rgba=GRAY, display_name="Gray PLA"
        )
        session.add(product)
        session.commit()
        return product.id


def add_spool(app: FastAPI, product_id: int, grams_left: int, tray_uid: str | None = None) -> int:
    """An open 1 kg roll of the product; slot 1's roll when given its tray UID."""
    with app.state.session_factory() as session:
        spool = Spool(
            product_id=product_id,
            tray_uid=tray_uid,
            state=SpoolState.OPEN,
            net_weight_g=1000,
            grams_left_g=grams_left,
        )
        session.add(spool)
        session.commit()
        return spool.id


def slot_1_roll(app: FastAPI, product_id: int, grams_left: int = 780, uid: str = SLOT_1_UID) -> int:
    return add_spool(app, product_id, grams_left, _hex_uid(uid))


def grams_left(app: FastAPI, spool_id: int) -> int | None:
    with app.state.session_factory() as session:
        return session.get_one(Spool, spool_id).grams_left_g


def jobs(app: FastAPI) -> list[dict[str, Any]]:
    """The print jobs, newest first, each with what it used of each spool as the Printer page
    shows it. The page's list is the Rust front door's, so this reads the database."""
    query = select(PrintJob).order_by(PrintJob.started_at.desc(), PrintJob.id.desc())
    with app.state.session_factory() as session:
        return [
            {"slots": [{"usage": _usage_of(slot)} for slot in job.slots]}
            for job in session.scalars(query)
        ]


def _usage_of(slot: PrintJobSlot) -> dict[str, Any] | None:
    if slot.spool_id is None:
        return None
    found = job_usage.used_on(slot)
    return {
        "spool_id": slot.spool_id,
        "used_g": found.grams,
        "source": found.source.value,
        "ams_g": slot.ams_g,
        "estimate_g": slot.estimate_g,
    }


def usage(job: dict[str, Any]) -> list[dict[str, Any]]:
    """Each used spool's usage, by slot."""
    return [slot["usage"] for slot in job["slots"] if slot["usage"] is not None]


def test_an_unlinked_job_uses_the_ams_figure_and_the_ams_keeps_grams_left(
    app: FastAPI, frank: TestClient, gray: int, p1s: Feed
) -> None:
    roll = slot_1_roll(app, gray)

    p1s.play(dropping("2000000001", 75))

    [job] = jobs(app)
    [used] = usage(job)
    # 78 % to 75 % of a 1 kg roll.
    assert used["spool_id"] == roll
    assert (used["used_g"], used["source"]) == (30, "ams")
    assert (used["ams_g"], used["estimate_g"]) == (30, None)
    # The AMS set it to 75 % of 1 kg; the job's usage didn't lower it again.
    assert grams_left(app, roll) == 750


def test_an_unlinked_job_counts_a_negative_ams_figure_as_nothing_used(
    app: FastAPI, frank: TestClient, gray: int, p1s: Feed
) -> None:
    """The AMS's figure jumps about: here it ends higher than it started."""
    roll = slot_1_roll(app, gray)

    p1s.play(dropping("2000000001", 80))

    [used] = usage(jobs(app)[0])
    assert (used["used_g"], used["source"], used["ams_g"]) == (0, "ams", -20)
    assert grams_left(app, roll) == 800


def test_an_unlinked_job_on_a_spool_the_ams_doesnt_measure_used_unknown_grams(
    app: FastAPI, frank: TestClient, gray: int, p1s: Feed
) -> None:
    roll = slot_1_roll(app, gray, grams_left=500)
    start, end = finished_print("2000000001")

    p1s.play(remain([*start, *end], -1))

    [used] = usage(jobs(app)[0])
    assert used["spool_id"] == roll
    assert (used["used_g"], used["source"], used["ams_g"], used["estimate_g"]) == (
        None,
        "unknown",
        None,
        None,
    )
    assert grams_left(app, roll) == 500


def _linked(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed, job_count: int = 2
) -> tuple[int, int]:
    """A request holding 100 g of another gray roll, marked on the P1S: its ID, and the
    held roll."""
    held = add_spool(app, gray, 1000)
    request_id = queued(sam, frank, gray, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=job_count)
    return request_id, held


def test_a_linked_job_uses_its_estimate_and_keeps_the_ams_figure_beside_it(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    """The job prints from a different roll of the held product than the one held."""
    request_id, held = _linked(app, sam, frank, gray, p1s)
    roll = slot_1_roll(app, gray)

    p1s.play(dropping("2000000001", 75))

    [used] = usage(jobs(app)[0])
    # 100 g held over 2 jobs: 50 g this job.
    assert (used["spool_id"], used["used_g"], used["source"]) == (roll, 50, "estimate")
    assert (used["ams_g"], used["estimate_g"]) == (30, 50)
    # The AMS sets the used roll's grams left; the held roll's stay as they were.
    assert (grams_left(app, roll), grams_left(app, held)) == (750, 1000)
    [shown] = read(frank, request_id)["print_jobs"][0]["jobs"]
    assert [(u["used_g"], u["source"], u["ams_g"]) for u in shown["usage"]] == [
        (50, "estimate", 30)
    ]


def test_a_linked_job_with_no_drop_uses_its_estimate(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    _linked(app, sam, frank, gray, p1s)
    roll = slot_1_roll(app, gray)
    start, end = finished_print("2000000001")

    p1s.play([*start, *end])

    [used] = usage(jobs(app)[0])
    assert (used["used_g"], used["source"], used["ams_g"], used["estimate_g"]) == (
        50,
        "estimate",
        0,
        50,
    )
    assert grams_left(app, roll) == 780


def test_a_linked_job_lowers_grams_left_on_a_spool_the_ams_doesnt_measure(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    _linked(app, sam, frank, gray, p1s)
    roll = slot_1_roll(app, gray, grams_left=500)
    start, end = finished_print("2000000001")

    p1s.play(remain([*start, *end], -1))

    [used] = usage(jobs(app)[0])
    assert (used["used_g"], used["source"], used["ams_g"]) == (50, "estimate", None)
    assert grams_left(app, roll) == 450


def test_a_failed_jobs_estimate_is_scaled_by_how_far_it_got(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    _linked(app, sam, frank, gray, p1s)
    roll = slot_1_roll(app, gray, grams_left=500, uid=STOPPED_SLOT_1_UID)

    p1s.play(remain([*FAILED_UNTIL_RUNNING, *FAILED_ENDING], -1))

    # Stopped at 80 %: 80 % of the job's 50 g.
    [used] = usage(jobs(app)[0])
    assert (used["spool_id"], used["used_g"], used["source"]) == (roll, 40, "estimate")
    assert grams_left(app, roll) == 460


# Slot 3 of the captures, and a report pointing the job at it.
SLOT_3_UID = "redacted-f50bfdbecda2"
TO_SLOT_3 = '{"print": {"command": "push_status", "ams": {"tray_now": "3"}}}'


def test_an_estimate_is_split_evenly_over_the_spools_of_the_product_the_job_used(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    _linked(app, sam, frank, gray, p1s)
    first = slot_1_roll(app, gray, grams_left=500)
    # Slot 3's roll, known to RollCall as another gray roll.
    second = add_spool(app, gray, 600, _hex_uid(SLOT_3_UID))
    start, end = finished_print("2000000001")
    half = len(end) // 2

    p1s.play(remain([*start, *end[:half], TO_SLOT_3, *end[half:]], -1))

    used = usage(jobs(app)[0])
    assert [(u["spool_id"], u["used_g"], u["source"]) for u in used] == [
        (first, 25, "estimate"),
        (second, 25, "estimate"),
    ]
    # The AMS measures slot 3's roll (74 % in the captures), so it keeps setting its grams.
    assert (grams_left(app, first), grams_left(app, second)) == (475, 740)


def test_a_request_says_whether_the_caller_may_correct_its_jobs_grams(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    request_id, _ = _linked(app, sam, frank, gray, p1s)

    assert read(frank, request_id)["can_correct_usage"] is True
    assert read(sam, request_id)["can_correct_usage"] is False


def test_a_requester_sees_their_requests_print_jobs_without_grams(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    """A Requester sees their own request's print jobs and badge only (#80)."""
    request_id, _ = _linked(app, sam, frank, gray, p1s)
    slot_1_roll(app, gray)

    p1s.play(dropping("2000000001", 75))

    [mine] = read(sam, request_id)["print_jobs"][0]["jobs"]
    assert (mine["result"], mine["printer_name"]) == ("finished", "P1S")
    assert mine["ended_at"] is not None
    assert mine["usage"] is None
    [staffs] = read(frank, request_id)["print_jobs"][0]["jobs"]
    assert [u["used_g"] for u in staffs["usage"]] == [50]


def test_a_linked_job_on_a_product_its_request_doesnt_hold_has_no_estimate(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    _linked(app, sam, frank, gray, p1s)
    with app.state.session_factory() as session:
        other = Product(
            material_id="GFA00", filament_type="PLA", color_rgba="FFFFFFFF", display_name="White"
        )
        session.add(other)
        session.commit()
        white = other.id
    slot_1_roll(app, white)

    p1s.play(dropping("2000000001", 75))

    [used] = usage(jobs(app)[0])
    assert (used["used_g"], used["source"], used["estimate_g"]) == (30, "ams", None)


def test_a_failed_job_whose_progress_wasnt_seen_has_no_estimate(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    """The link went down mid-print, and the job had failed by the time it reconnected."""
    _linked(app, sam, frank, gray, p1s)
    roll = slot_1_roll(app, gray, grams_left=500, uid=STOPPED_SLOT_1_UID)
    failed = next(i for i, line in enumerate(FAILED_ENDING) if '"FAILED"' in line)
    p1s.play(remain([*FAILED_UNTIL_RUNNING, *FAILED_ENDING[: failed - 5]], -1))
    after = Feed(app, p1s.link.printer_id, "P1S", "01P00A000000001")
    after.now = p1s.now
    after.play(remain(FAILED_ENDING[failed:], -1))

    [used] = usage(jobs(app)[0])
    assert (used["used_g"], used["source"], used["estimate_g"]) == (None, "unknown", None)
    assert grams_left(app, roll) == 500


def test_a_job_on_a_spool_of_unknown_grams_left_leaves_them_unknown(
    app: FastAPI, sam: TestClient, frank: TestClient, gray: int, p1s: Feed
) -> None:
    _linked(app, sam, frank, gray, p1s)
    roll = add_spool(app, gray, 0, _hex_uid(SLOT_1_UID))
    with app.state.session_factory() as session:
        session.get_one(Spool, roll).grams_left_g = None
        session.commit()
    start, end = finished_print("2000000001")

    p1s.play(remain([*start, *end], -1))

    [used] = usage(jobs(app)[0])
    assert (used["used_g"], used["source"]) == (50, "estimate")
    assert grams_left(app, roll) is None
