"""A request's holds shrink as its print jobs finish (#354): the captured P1S prints fed
through the printer link's report handler, with Print Requests wired into the app's sessions
as at start (ADR-0020)."""

from typing import Any

import pytest
from api_helpers import CSRF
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
    set_job_count,
)
from request_helpers import REQUESTS, person, stock

from rollcall.domain.enums import Role

BLACK_PLA = "000000FF"


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


@pytest.fixture
def pla(client: TestClient, token: str) -> int:
    return stock(client, token, BLACK_PLA, "PLA", "received")


@pytest.fixture
def p1s(app: FastAPI) -> Feed:
    serial = "01P00A000000001"
    return Feed(app, add_printer(app, "P1S", serial), "P1S", serial)


def _held(request: dict[str, Any]) -> list[int]:
    """The grams of each hold of its one choice."""
    [choice] = request["choices"]
    return [h["grams"] for h in choice["holds"]]


def _short(request: dict[str, Any]) -> int | None:
    [choice] = request["choices"]
    return choice["short_g"]


def _finish(feed: Feed, task: str) -> None:
    start, end = finished_print(task)
    feed.play([*start, *end])


def test_each_finished_job_shrinks_the_holds_by_its_share(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=3)

    _finish(p1s, "2000000001")
    first = read(frank, request_id)
    _finish(p1s, "2000000002")
    second = read(frank, request_id)

    # 100 g over 3 jobs: 34 g a job, rounded up.
    assert (first["status"], _held(first), _short(first)) == ("queued", [66], 0)
    assert (second["status"], _held(second), _short(second)) == ("queued", [32], 0)


def test_changing_the_job_count_sets_the_share_again(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")

    changed = set_job_count(frank, request_id, 4)
    _finish(p1s, "2000000002")
    second = read(frank, request_id)
    _finish(p1s, "2000000003")
    third = read(frank, request_id)
    _finish(p1s, "2000000004")
    done = read(frank, request_id)

    assert changed.status_code == 200, changed.text
    assert _held(changed.json()) == [50]
    # The 50 g left over the 3 jobs still to print: 17 g a job.
    assert (_held(second), _held(third)) == ([33], [16])
    # Done releases what's left.
    assert (done["status"], _held(done)) == ("done", [])


def test_a_hold_changed_by_hand_between_jobs_shrinks_by_its_grams_over_the_jobs_left(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=3)
    _finish(p1s, "2000000001")
    between = read(frank, request_id)
    [hold] = between["choices"][0]["holds"]
    body = {"from_status": "queued", "spool_id": hold["spool_id"], "grams": 70}
    changed = frank.put(f"{REQUESTS}/{request_id}/holds/{hold['id']}", json=body, headers=CSRF)

    _finish(p1s, "2000000002")

    assert changed.status_code == 200, changed.text
    # The new 70 g hold over the 2 jobs still to print: 35 g a job.
    assert _held(read(frank, request_id)) == [35]


def test_a_failed_job_or_one_whose_end_wasnt_seen_leaves_the_holds(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    p1s.play([*FAILED_UNTIL_RUNNING, *FAILED_ENDING])
    failed = read(frank, request_id)
    unseen_start, _ = finished_print("2000000001")
    # The next job's reports from its PREPARE on: the one before's end was never reported.
    _, next_end = finished_print("2000000002")
    p1s.play([*unseen_start, *next_end])

    shown = read(frank, request_id)

    assert (failed["status"], _held(failed)) == ("queued", [100])
    # Only the job that finished took its share, 50 g.
    assert [j["result"] for j in shown["print_jobs"][0]["jobs"]] == [
        "finished",
        "end_not_seen",
        "failed",
    ]
    assert (shown["status"], _held(shown)) == ("queued", [50])


def _spool(request: dict[str, Any]) -> int:
    [choice] = request["choices"]
    [hold] = choice["holds"]
    return hold["spool_id"]


def _grams_left(frank: TestClient, spool_id: int, grams: int) -> None:
    response = frank.patch(f"/api/v1/spools/{spool_id}", json={"grams_left_g": grams}, headers=CSRF)
    assert response.status_code == 200, response.text


def test_a_failed_job_that_used_filament_sends_the_request_to_waiting_on_filament(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=300)
    marked(frank, request_id, p1s.link.printer_id)
    spool_id = _spool(read(frank, request_id))
    p1s.play(FAILED_UNTIL_RUNNING)
    # The failed print used all but 250 g of the spool.
    _grams_left(frank, spool_id, 250)

    p1s.play(FAILED_ENDING)
    waiting = read(frank, request_id)
    _grams_left(frank, spool_id, 1000)
    queued_again = read(frank, request_id)

    assert (waiting["status"], _held(waiting), _short(waiting)) == (
        "waiting_on_filament",
        [300],
        50,
    )
    assert waiting["history"][0]["printer_name"] == "P1S"
    # Still marked, so the retry links on its own once there is filament.
    assert [m["printer_name"] for m in waiting["next_to_print"]] == ["P1S"]
    assert (queued_again["status"], _short(queued_again)) == ("queued", 0)


def test_a_request_between_jobs_waits_on_filament_once_its_holds_cant_be_covered(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=300)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    spool_id = _spool(read(frank, request_id))

    # The 150 g still held is no longer on the spool.
    _grams_left(frank, spool_id, 100)
    waiting = read(frank, request_id)
    _grams_left(frank, spool_id, 150)
    queued_again = read(frank, request_id)

    assert (waiting["status"], _held(waiting), _short(waiting)) == (
        "waiting_on_filament",
        [150],
        50,
    )
    assert (queued_again["status"], _short(queued_again)) == ("queued", 0)
