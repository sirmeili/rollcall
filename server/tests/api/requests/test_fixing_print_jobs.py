"""Fixing print jobs after the fact (#355): linking a job to a request afterwards, unlinking
a wrong one, correcting a job's result, and lowering the job count to finish a request. The
captured P1S prints are fed through the printer link's report handler, with Print Requests
wired into the app's sessions as at start (ADR-0020)."""

from typing import Any

import pytest
from api_helpers import CSRF, admin
from email_helpers import email_on, sent
from fake_outbox import FakeOutbox
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import (
    FAILED_ENDING,
    FAILED_UNTIL_RUNNING,
    Feed,
    add_printer,
    correct,
    finished_print,
    latest_job,
    link,
    marked,
    print_jobs,
    queued,
    read,
    set_job_count,
    unlink,
)
from request_helpers import REQUESTS, move, person, put_in, stock

from rollcall.domain.enums import Role

BLACK_PLA = "000000FF"


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


@pytest.fixture
def eve(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "eve", Role.EDITOR, requester=False)


@pytest.fixture
def pla(client: TestClient, token: str) -> int:
    return stock(client, token, BLACK_PLA, "PLA", "received")


@pytest.fixture
def p1s(app: FastAPI) -> Feed:
    serial = "01P00A000000001"
    return Feed(app, add_printer(app, "P1S", serial), "P1S", serial)


def _progress(request: dict[str, Any]) -> tuple[int, int, int] | None:
    found = request["progress"]
    return None if found is None else (found["finished"], found["failed"], found["job_count"])


def _held(request: dict[str, Any]) -> list[int]:
    [choice] = request["choices"]
    return [h["grams"] for h in choice["holds"]]


def _finish(feed: Feed, task: str) -> None:
    start, end = finished_print(task)
    feed.play([*start, *end])


def _start(feed: Feed, task: str) -> None:
    start, _ = finished_print(task)
    feed.play(start)


def _entry(request: dict[str, Any], kind: str) -> dict[str, Any]:
    return next(h for h in request["history"] if h["kind"] == kind)


# Linking afterwards


def test_linking_a_finished_job_shrinks_the_holds_and_may_finish_the_request(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, p1s: Feed
) -> None:
    _finish(p1s, "2000000001")
    first = latest_job(frank)
    _finish(p1s, "2000000002")
    second = latest_job(frank)
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)

    once = link(eve, request_id, first)
    twice = link(eve, request_id, second)

    assert once.status_code == 200, once.text
    assert (once.json()["status"], _progress(once.json()), _held(once.json())) == (
        "queued",
        (1, 0, 2),
        [50],
    )
    entry = _entry(once.json(), "job_linked")
    assert (entry["username"], entry["printer_name"]) == ("eve", "P1S")
    assert twice.status_code == 200, twice.text
    # Done releases what's left, and clears the mark.
    done = twice.json()
    assert (done["status"], _progress(done), _held(done)) == ("done", (2, 0, 2), [])
    assert done["next_to_print"] == []


def test_linking_a_running_job_moves_the_request_to_printing(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    _start(p1s, "2000000001")
    request_id = queued(sam, frank, pla)

    response = link(frank, request_id, latest_job(frank))
    _, end = finished_print("2000000001")
    p1s.play(end)

    assert response.status_code == 200, response.text
    assert response.json()["status"] == "printing"
    # Its end then counts as a live one would.
    assert read(frank, request_id)["status"] == "done"


def test_linking_a_failed_job_counts_it_failed_and_leaves_the_holds(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    p1s.play([*FAILED_UNTIL_RUNNING, *FAILED_ENDING])
    request_id = queued(sam, frank, pla, grams=100)

    shown = link(frank, request_id, latest_job(frank)).json()

    assert (shown["status"], _progress(shown), _held(shown)) == ("queued", (0, 1, 1), [100])


def test_a_job_already_linked_is_not_linked_again(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    first = queued(sam, frank, pla)
    marked(frank, first, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    second = queued(sam, frank, pla)

    response = link(frank, second, latest_job(frank))

    assert response.status_code == 409, response.text
    assert read(frank, second)["print_jobs"][0]["jobs"] == []


@pytest.mark.parametrize("status", ["approved", "printing", "failed", "done", "cancelled"])
def test_a_job_is_linked_only_to_a_queued_or_waiting_request(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed, status: str
) -> None:
    _finish(p1s, "2000000001")
    request_id = queued(sam, frank, pla)
    put_in(frank, request_id, status)

    response = link(frank, request_id, latest_job(frank), from_status=status)

    assert response.status_code == 403, response.text


def test_a_job_is_linked_to_a_request_waiting_on_filament(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    _finish(p1s, "2000000001")
    request_id = queued(sam, frank, pla)
    put_in(frank, request_id, "waiting_on_filament")

    response = link(frank, request_id, latest_job(frank), from_status="waiting_on_filament")

    assert response.status_code == 200, response.text
    assert response.json()["status"] == "done"


def test_linking_names_the_status_it_saw_and_a_job_that_exists(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    _finish(p1s, "2000000001")
    request_id = queued(sam, frank, pla)

    stale = link(frank, request_id, latest_job(frank), from_status="waiting_on_filament")
    missing = link(frank, request_id, 9999)

    assert (stale.status_code, missing.status_code) == (409, 404)
    assert read(frank, request_id)["status"] == "queued"


def test_requesters_viewers_and_tokens_may_not_fix_print_jobs(
    app: FastAPI, client: TestClient, sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    _finish(p1s, "2000000001")
    job_id = latest_job(frank)
    request_id = queued(sam, frank, pla)
    viewer = person(app, "val", requester=False)
    body = {"from_status": "queued", "print_job_id": job_id}

    by_sam = link(sam, request_id, job_id)
    by_viewer = link(viewer, request_id, job_id)
    by_token = client.post(f"{REQUESTS}/{request_id}/print-jobs", json=body, headers=admin())
    corrected_by_sam = correct(sam, job_id, "failed")
    corrected_by_token = client.put(
        f"/api/v1/print-jobs/{job_id}/result", json={"result": "failed"}, headers=admin()
    )

    codes = [
        r.status_code for r in (by_sam, by_viewer, by_token, corrected_by_sam, corrected_by_token)
    ]
    assert codes == [403, 403, 403, 403, 403]
    assert print_jobs(frank)[0]["result"] == "finished"


# Unlinking


def test_unlinking_a_finished_job_puts_its_share_back_and_recounts(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    job_id = latest_job(frank)

    response = unlink(eve, request_id, job_id)

    assert response.status_code == 200, response.text
    shown = response.json()
    assert (shown["status"], shown["progress"], _held(shown)) == ("queued", None, [100])
    entry = _entry(shown, "job_unlinked")
    assert (entry["username"], entry["printer_name"]) == ("eve", "P1S")
    # The job is kept, belonging to no request: it can be linked again.
    assert link(eve, request_id, job_id).status_code == 200


def test_unlinking_the_running_job_moves_the_request_back_to_queued(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id)
    _start(p1s, "2000000001")

    response = unlink(frank, request_id, latest_job(frank), from_status="printing")
    _, end = finished_print("2000000001")
    p1s.play(end)

    assert response.status_code == 200, response.text
    assert response.json()["status"] == "queued"
    # Its end no longer counts for the request.
    assert read(frank, request_id)["status"] == "queued"


@pytest.mark.parametrize("status", ["done", "picked_up", "cancelled", "failed"])
def test_unlinking_is_refused_once_the_request_is_closed(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed, status: str
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    put_in(frank, request_id, status)

    response = unlink(frank, request_id, latest_job(frank), from_status=status)

    assert response.status_code == 403, response.text
    assert read(frank, request_id)["progress"] is not None


def test_only_the_requests_own_job_is_unlinked(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    _finish(p1s, "2000000001")
    request_id = queued(sam, frank, pla)

    response = unlink(frank, request_id, latest_job(frank))

    assert response.status_code == 404, response.text


def test_a_job_of_an_earlier_attempt_is_not_unlinked(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    job_id = latest_job(frank)
    put_in(frank, request_id, "printing")
    assert move(frank, request_id, "printing", "failed").status_code == 200
    reprinted = move(frank, request_id, "failed", "queued")
    assert reprinted.status_code == 200, reprinted.text

    response = unlink(frank, request_id, job_id, from_status=reprinted.json()["status"])

    assert response.status_code == 403, response.text


def test_unlinking_names_the_status_it_saw(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")

    response = unlink(frank, request_id, latest_job(frank), from_status="printing")

    assert response.status_code == 409, response.text
    assert read(frank, request_id)["progress"] is not None


def test_unlinking_after_the_hold_was_changed_by_hand_holds_the_share_again(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    [hold] = read(frank, request_id)["choices"][0]["holds"]
    body = {"from_status": "queued", "spool_id": hold["spool_id"], "grams": 70}
    changed = frank.put(f"{REQUESTS}/{request_id}/holds/{hold['id']}", json=body, headers=CSRF)
    assert changed.status_code == 200, changed.text

    shown = unlink(frank, request_id, latest_job(frank)).json()

    # The share went to a hold released since, so the 30 g still wanted are held anew.
    assert (shown["status"], sum(_held(shown)), shown["choices"][0]["short_g"]) == (
        "queued",
        100,
        0,
    )


# Correcting a result


def test_correcting_a_finished_job_to_failed_puts_its_share_back(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    job_id = latest_job(frank)

    response = correct(eve, job_id, "failed")

    assert response.status_code == 204, response.text
    shown = read(frank, request_id)
    assert (shown["status"], _progress(shown), _held(shown)) == ("queued", (0, 1, 2), [100])
    entry = _entry(shown, "result_corrected")
    assert (entry["username"], entry["from_value"], entry["to_value"]) == (
        "eve",
        "finished",
        "failed",
    )
    assert print_jobs(frank)[0]["result_corrected"] is True


def test_correcting_a_failed_job_to_finished_counts_it_and_may_finish_the_request(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id)
    p1s.play([*FAILED_UNTIL_RUNNING, *FAILED_ENDING])

    correct(frank, latest_job(frank), "finished")

    shown = read(frank, request_id)
    assert (shown["status"], _progress(shown), _held(shown)) == ("done", (1, 0, 1), [])


def test_settling_a_job_whose_end_wasnt_seen(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    unseen_start, _ = finished_print("2000000001")
    # The next job's reports from its PREPARE on: the one before's end was never reported.
    next_start, _ = finished_print("2000000002")
    p1s.play([*unseen_start, *next_start[-1:]])
    unseen = print_jobs(frank)[1]
    assert unseen["result"] == "end_not_seen"

    correct(frank, unseen["id"], "finished")

    shown = read(frank, request_id)
    # The next job is running on the same mark: still Printing, one of two printed.
    assert (shown["status"], _progress(shown), _held(shown)) == ("printing", (1, 0, 2), [50])


def test_settling_an_unseen_end_as_failed_leaves_the_holds(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    unseen_start, _ = finished_print("2000000001")
    _, next_end = finished_print("2000000002")
    p1s.play([*unseen_start, *next_end])
    unseen = print_jobs(frank)[1]

    correct(frank, unseen["id"], "failed")

    shown = read(frank, request_id)
    assert (shown["status"], _progress(shown), _held(shown)) == ("queued", (1, 1, 2), [50])


def test_an_unlinked_jobs_result_is_corrected_on_its_own(
    frank: TestClient, eve: TestClient, p1s: Feed
) -> None:
    p1s.play([*FAILED_UNTIL_RUNNING, *FAILED_ENDING])

    response = correct(eve, latest_job(frank), "finished")

    assert response.status_code == 204, response.text
    [job] = print_jobs(frank)
    assert (job["result"], job["result_corrected"]) == ("finished", True)


def test_a_running_job_or_a_result_other_than_finished_or_failed_is_not_given(
    frank: TestClient, p1s: Feed
) -> None:
    _start(p1s, "2000000001")
    job_id = latest_job(frank)

    running = correct(frank, job_id, "finished")
    unseen = correct(frank, job_id, "end_not_seen")

    assert (running.status_code, unseen.status_code) == (403, 422)
    assert print_jobs(frank)[0]["result"] is None


@pytest.mark.parametrize("status", ["done", "picked_up", "cancelled", "failed"])
def test_correcting_is_refused_once_the_request_is_closed(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed, status: str
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    put_in(frank, request_id, status)

    response = correct(frank, latest_job(frank), "failed")

    assert response.status_code == 403, response.text
    assert print_jobs(frank)[0]["result"] == "finished"


def test_the_same_result_again_changes_nothing(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    before = read(frank, request_id)["history"]

    response = correct(frank, latest_job(frank), "finished")

    assert response.status_code == 204, response.text
    assert read(frank, request_id)["history"] == before
    assert print_jobs(frank)[0]["result_corrected"] is False


# Lowering the job count


def test_lowering_the_job_count_to_the_jobs_finished_moves_the_request_to_done(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=3)
    _finish(p1s, "2000000001")

    response = set_job_count(eve, request_id, 1)

    assert response.status_code == 200, response.text
    shown = response.json()
    assert (shown["status"], _progress(shown), _held(shown)) == ("done", (1, 0, 1), [])
    entry = _entry(shown, "job_count_changed")
    assert (entry["username"], entry["from_value"], entry["to_value"]) == ("eve", "3", "1")


def test_lowering_the_job_count_below_the_jobs_finished_keeps_the_jobs_finished(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    marked(frank, request_id, p1s.link.printer_id, job_count=4)
    _finish(p1s, "2000000001")
    _finish(p1s, "2000000002")

    shown = set_job_count(frank, request_id, 1).json()

    # "2 of 2 printed", never "2 of 1".
    assert (shown["status"], _progress(shown)) == ("done", (2, 0, 2))


# Notifications


def test_fixes_notify_the_first_start_and_done_only(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    sam: TestClient,
    frank: TestClient,
    pla: int,
    p1s: Feed,
) -> None:
    sam.patch("/api/v1/auth/me", json={"email": "sam@example.com"}, headers=CSRF)
    email_on(client)
    _start(p1s, "2000000001")
    request_id = queued(sam, frank, pla, grams=100)
    sent(app, outbox)

    job_id = latest_job(frank)

    link(frank, request_id, job_id)
    started = _subjects(app, outbox)
    unlink(frank, request_id, job_id, from_status="printing")
    link(frank, request_id, job_id)
    again = _subjects(app, outbox)
    unlink(frank, request_id, job_id, from_status="printing")
    _, end = finished_print("2000000001")
    p1s.play(end)
    correct(frank, job_id, "failed")
    link(frank, request_id, job_id)
    quiet = _subjects(app, outbox)
    correct(frank, job_id, "finished")
    done = _subjects(app, outbox)

    assert started == ["Your print request is printing: Lithophane lamp shade"]
    # Later starts, failed jobs and unlinking tell no one.
    assert (again, quiet) == ([], [])
    assert done == ["Your print is done: Lithophane lamp shade"]


def _subjects(app: FastAPI, outbox: FakeOutbox) -> list[str]:
    return [m["Subject"] for m in sent(app, outbox)]


# What the screens are told


def test_recent_jobs_name_the_request_each_belongs_to(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    _finish(p1s, "2000000001")
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000002")

    mine, lone = print_jobs(frank)

    assert lone["request"] is None
    assert mine["request"] == {
        "id": request_id,
        "title": "Lithophane lamp shade",
        "status": "queued",
        "progress": {"finished": 1, "failed": 0, "job_count": 2},
    }


@pytest.mark.parametrize(
    ("status", "can_link", "can_fix"),
    [
        ("queued", True, True),
        ("waiting_on_filament", True, True),
        ("printing", False, True),
        ("done", False, False),
        ("approved", False, False),
    ],
)
def test_editors_are_offered_the_fixes_the_requests_status_allows(
    sam: TestClient,
    frank: TestClient,
    eve: TestClient,
    pla: int,
    status: str,
    can_link: bool,
    can_fix: bool,
) -> None:
    request_id = queued(sam, frank, pla)
    put_in(frank, request_id, status)

    by_eve, by_sam = read(eve, request_id), read(sam, request_id)

    assert (by_eve["can_link_print_job"], by_eve["can_fix_print_jobs"]) == (can_link, can_fix)
    assert (by_sam["can_link_print_job"], by_sam["can_fix_print_jobs"]) == (False, False)


def test_a_requests_print_jobs_say_whether_a_person_corrected_them(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    _finish(p1s, "2000000001")
    correct(frank, latest_job(frank), "failed")

    [job] = read(sam, request_id)["print_jobs"][0]["jobs"]

    assert (job["result"], job["result_corrected"]) == ("failed", True)
