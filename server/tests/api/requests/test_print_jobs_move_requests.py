"""A printer's print jobs move the request marked Next to print on it (#353): the captured
P1S prints fed through the printer link's report handler, with Print Requests wired into the
app's sessions as at start (ADR-0020)."""

from typing import Any

import pytest
from api_helpers import CSRF
from email_helpers import email_on, sent
from fake_outbox import FakeOutbox
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import (
    FAILED_ENDING,
    FAILED_UNTIL_RUNNING,
    Feed,
    add_printer,
    finished_print,
    mark,
    marked,
    queued,
    read,
    set_job_count,
    without_ams,
)
from request_helpers import REQUESTS, person, put_in, stock

from rollcall.domain.enums import Role

BLACK_PLA = "000000FF"
TITLE = "Lithophane lamp shade"


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    user = person(app, "sam")
    user.patch("/api/v1/auth/me", json={"email": "sam@example.com"}, headers=CSRF)
    return user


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


@pytest.fixture
def x1c(app: FastAPI) -> Feed:
    serial = "00M00A000000002"
    return Feed(app, add_printer(app, "X1C", serial), "X1C", serial)


def _printer(feed: Feed) -> int:
    return feed.link.printer_id


def _progress(request: dict[str, Any]) -> tuple[int, int, int] | None:
    found = request["progress"]
    return None if found is None else (found["finished"], found["failed"], found["job_count"])


def _results(request: dict[str, Any]) -> list[tuple[str, str | None]]:
    """The current attempt's jobs, newest first: printer and result."""
    return [(j["printer_name"], j["result"]) for j in request["print_jobs"][0]["jobs"]]


def _moves(request: dict[str, Any]) -> list[tuple[str, str, bool, str | None]]:
    """Its status changes, oldest first: to, from, automatic, printer."""
    return [
        (h["from_value"], h["to_value"], h["automatic"], h["printer_name"])
        for h in reversed(request["history"])
        if h["kind"] == "status_changed"
    ]


def _subjects(app: FastAPI, outbox: FakeOutbox) -> list[str]:
    return [m["Subject"] for m in sent(app, outbox)]


def test_a_job_that_starts_on_a_marked_printer_moves_its_request_to_printing(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s))
    until_running, _ = finished_print("2000000001")

    p1s.play(until_running)

    shown = read(frank, request_id)
    assert shown["status"] == "printing"
    assert _moves(shown)[-1] == ("queued", "printing", True, "P1S")
    assert _results(shown) == [("P1S", None)]
    assert _progress(shown) == (0, 0, 1)
    # Still marked, so a retry links on its own.
    assert [m["printer_name"] for m in shown["next_to_print"]] == ["P1S"]


def test_a_job_on_an_unmarked_printer_belongs_to_no_request(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed, x1c: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(x1c))

    p1s.play([*sum(finished_print("2000000001"), [])])

    shown = read(frank, request_id)
    assert (shown["status"], _results(shown), _progress(shown)) == ("queued", [], None)


def test_the_request_is_done_once_its_job_count_of_jobs_have_finished(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    sam: TestClient,
    frank: TestClient,
    pla: int,
    p1s: Feed,
) -> None:
    email_on(client)
    request_id = queued(sam, frank, pla, grams=300)
    marked(frank, request_id, _printer(p1s), job_count=2)
    sent(app, outbox)
    first_start, first_end = finished_print("2000000001")
    second_start, second_end = finished_print("2000000002")

    p1s.play(first_start)
    after_start = read(frank, request_id)
    p1s.play(first_end)
    between = read(frank, request_id)
    p1s.play(second_start)
    p1s.play(second_end)
    done = read(frank, request_id)

    assert (after_start["status"], between["status"], done["status"]) == (
        "printing",
        "queued",
        "done",
    )
    assert _progress(between) == (1, 0, 2)
    assert [m["printer_name"] for m in between["next_to_print"]] == ["P1S"]
    assert _progress(done) == (2, 0, 2)
    assert _results(done) == [("P1S", "finished"), ("P1S", "finished")]
    assert _moves(done)[-4:] == [
        ("queued", "printing", True, "P1S"),
        ("printing", "queued", True, "P1S"),
        ("queued", "printing", True, "P1S"),
        ("printing", "done", True, "P1S"),
    ]
    # Done released the holds and cleared the mark.
    [choice] = done["choices"]
    assert (choice["holds"], done["next_to_print"]) == ([], [])
    # Told once when it first started printing, and when it was done.
    assert _subjects(app, outbox) == [
        f"Your print request is printing: {TITLE}",
        f"Your print is done: {TITLE}",
    ]


def test_a_failed_job_sends_the_request_back_to_queued_still_marked(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    sam: TestClient,
    frank: TestClient,
    pla: int,
    p1s: Feed,
) -> None:
    email_on(client)
    request_id = queued(sam, frank, pla, grams=300)
    marked(frank, request_id, _printer(p1s))
    p1s.play(FAILED_UNTIL_RUNNING)
    sent(app, outbox)

    p1s.play(FAILED_ENDING)

    shown = read(frank, request_id)
    assert shown["status"] == "queued"
    assert _results(shown) == [("P1S", "failed")]
    assert _progress(shown) == (0, 1, 1)
    assert [m["printer_name"] for m in shown["next_to_print"]] == ["P1S"]
    # Its holds are left as they are, and no one is told.
    [choice] = shown["choices"]
    assert [h["grams"] for h in choice["holds"]] == [300]
    assert _subjects(app, outbox) == []


def test_the_retry_after_a_failed_job_links_on_its_own_and_notifies_no_one(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    sam: TestClient,
    frank: TestClient,
    pla: int,
    p1s: Feed,
) -> None:
    email_on(client)
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s))
    p1s.play([*FAILED_UNTIL_RUNNING, *FAILED_ENDING])
    sent(app, outbox)
    retry_start, retry_end = finished_print("2000000003")

    p1s.play(retry_start)
    printing = read(frank, request_id)
    p1s.play(retry_end)

    done = read(frank, request_id)
    assert printing["status"] == "printing"
    assert done["status"] == "done"
    assert _results(done) == [("P1S", "finished"), ("P1S", "failed")]
    assert _progress(done) == (1, 1, 1)
    # Printing again in the same attempt tells no one; Done does.
    assert _subjects(app, outbox) == [f"Your print is done: {TITLE}"]


def test_a_job_whose_end_wasnt_seen_sends_the_request_back_to_queued(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s), job_count=2)
    first_start, _ = finished_print("2000000001")
    # The second job's reports from its PREPARE on, after its start command: the first
    # job's end was never reported.
    _, second_end = finished_print("2000000002")
    p1s.play(first_start)

    p1s.play(second_end)

    shown = read(frank, request_id)
    assert _results(shown)[-1] == ("P1S", "end_not_seen")
    # The second job linked on its own and finished; one of two is printed.
    assert _results(shown)[0] == ("P1S", "finished")
    assert (shown["status"], _progress(shown)) == ("queued", (1, 0, 2))


def test_two_printers_work_through_one_request(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed, x1c: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s), job_count=2)
    marked(frank, request_id, _printer(x1c), job_count=2)
    p1s_start, p1s_end = finished_print("2000000001")
    x1c_start, x1c_end = finished_print("3000000001")

    p1s.play(p1s_start)
    x1c.play(x1c_start)
    p1s.play(p1s_end)
    one_left = read(frank, request_id)
    x1c.play(x1c_end)

    done = read(frank, request_id)
    # Still Printing while the X1C's job runs.
    assert (one_left["status"], _progress(one_left)) == ("printing", (1, 0, 2))
    assert sorted(_results(one_left)) == [("P1S", "finished"), ("X1C", None)]
    assert (done["status"], _progress(done)) == ("done", (2, 0, 2))
    assert [m for m in _moves(done) if m[2]][-2:] == [
        ("queued", "printing", True, "P1S"),
        ("printing", "done", True, "X1C"),
    ]


def test_a_failed_job_keeps_the_request_printing_while_another_of_its_jobs_runs(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed, x1c: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s), job_count=2)
    marked(frank, request_id, _printer(x1c), job_count=2)
    x1c_start, _ = finished_print("3000000001")

    p1s.play(FAILED_UNTIL_RUNNING)
    x1c.play(x1c_start)
    p1s.play(FAILED_ENDING)

    shown = read(frank, request_id)
    assert (shown["status"], _progress(shown)) == ("printing", (0, 1, 2))


def test_a_started_request_waiting_on_filament_is_marked_and_its_job_moves_it_to_printing(
    app: FastAPI,
    client: TestClient,
    outbox: FakeOutbox,
    sam: TestClient,
    frank: TestClient,
    pla: int,
    p1s: Feed,
    x1c: Feed,
) -> None:
    email_on(client)
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s))
    p1s.play([*FAILED_UNTIL_RUNNING, *FAILED_ENDING])
    put_in(frank, request_id, "waiting_on_filament")
    sent(app, outbox)

    response = mark(frank, request_id, _printer(x1c), from_status="waiting_on_filament")
    x1c_start, _ = finished_print("3000000001")
    # Without the AMS, which would change stock and let the retry queue it first.
    x1c.play(without_ams(x1c_start))

    assert response.status_code == 200, response.text
    shown = read(frank, request_id)
    assert shown["status"] == "printing"
    assert _moves(shown)[-1] == ("waiting_on_filament", "printing", True, "X1C")
    # It was Printing before in this attempt, so no one is told.
    assert _subjects(app, outbox) == []


def test_a_waiting_request_with_no_job_in_this_attempt_is_not_marked(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    put_in(frank, request_id, "waiting_on_filament")

    response = mark(frank, request_id, _printer(p1s), from_status="waiting_on_filament")

    assert response.status_code == 403, response.text


def test_the_job_count_is_not_lowered_to_or_below_the_jobs_finished(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s), job_count=3)
    p1s.play([*sum(finished_print("2000000001"), [])])

    at_finished = set_job_count(frank, request_id, 1)
    above = set_job_count(frank, request_id, 2)

    assert at_finished.status_code == 422, at_finished.text
    assert "job_count" in at_finished.json()["detail"]["problems"]
    assert above.status_code == 200, above.text
    assert _progress(above.json()) == (1, 0, 2)


def test_a_new_attempt_takes_its_own_jobs(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s))
    p1s.play(FAILED_UNTIL_RUNNING)
    body = {"from_status": "printing", "to_status": "failed", "note": ""}
    assert frank.post(f"{REQUESTS}/{request_id}/moves", json=body, headers=CSRF).is_success
    p1s.play(FAILED_ENDING)
    choices = read(frank, request_id)["choices"]
    reprint = {
        "from_status": "failed",
        "to_status": "queued",
        "note": "",
        "grams": {str(c["id"]): 10 for c in choices},
    }
    assert frank.post(f"{REQUESTS}/{request_id}/moves", json=reprint, headers=CSRF).is_success

    shown = read(frank, request_id)

    assert (shown["attempt"], _progress(shown)) == (2, None)
    assert [(a["attempt"], len(a["jobs"])) for a in shown["print_jobs"]] == [(2, 0), (1, 1)]


def test_the_requester_sees_their_requests_jobs_and_progress(
    sam: TestClient, frank: TestClient, pla: int, p1s: Feed
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, _printer(p1s), job_count=2)
    p1s.play([*sum(finished_print("2000000001"), [])])

    shown = read(sam, request_id)
    [row] = sam.get(REQUESTS).json()

    assert _results(shown) == [("P1S", "finished")]
    assert _progress(shown) == (1, 0, 2)
    assert (row["id"], _progress(row)) == (request_id, (1, 0, 2))
