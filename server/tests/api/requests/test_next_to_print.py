"""Marking a request Next to print on a printer, with its job count (#353): who may, when,
one mark per printer, several printers per request, and changing the count."""

from typing import Any

import pytest
from api_helpers import CSRF, admin
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import (
    add_printer,
    mark,
    marked,
    queued,
    read,
    remove_printer,
    set_job_count,
)
from request_helpers import REQUESTS, person, put_in, stock, submitted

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
def p1s(app: FastAPI) -> int:
    return add_printer(app, "P1S", "01P00A000000001")


@pytest.fixture
def x1c(app: FastAPI) -> int:
    return add_printer(app, "X1C", "00M00A000000002")


def _marks(request: dict[str, Any]) -> list[str]:
    return [m["printer_name"] for m in request["next_to_print"]]


def test_an_editor_marks_a_queued_request_next_to_print_with_a_job_count(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, p1s: int
) -> None:
    request_id = queued(sam, frank, pla)

    response = mark(eve, request_id, p1s, job_count=6)

    assert response.status_code == 200, response.text
    shown = response.json()
    assert _marks(shown) == ["P1S"]
    assert shown["job_count"] == 6
    # No job yet, so no badge.
    assert shown["progress"] is None
    entries = [(h["kind"], h["username"], h["to_value"]) for h in shown["history"][:2]]
    assert entries == [("job_count_changed", "eve", "6"), ("next_to_print", "eve", "P1S")]


def test_the_job_count_is_1_unless_given(
    sam: TestClient, frank: TestClient, pla: int, p1s: int
) -> None:
    request_id = queued(sam, frank, pla)

    shown = mark(frank, request_id, p1s).json()

    assert (_marks(shown), shown["job_count"]) == (["P1S"], 1)
    assert [h["kind"] for h in shown["history"][:1]] == ["next_to_print"]


def test_a_request_may_be_marked_on_several_printers(
    sam: TestClient, frank: TestClient, pla: int, p1s: int, x1c: int
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s)

    shown = mark(frank, request_id, x1c).json()

    assert _marks(shown) == ["P1S", "X1C"]


def test_a_new_mark_replaces_the_printers_old_one(
    sam: TestClient, frank: TestClient, pla: int, p1s: int
) -> None:
    first = queued(sam, frank, pla)
    second = queued(sam, frank, pla)
    marked(frank, first, p1s)

    marked(frank, second, p1s)

    old = read(frank, first)
    assert _marks(old) == []
    assert (old["history"][0]["kind"], old["history"][0]["to_value"]) == ("unmarked", "P1S")
    assert _marks(read(frank, second)) == ["P1S"]


def test_marking_it_again_on_the_same_printer_only_sets_the_count(
    sam: TestClient, frank: TestClient, pla: int, p1s: int
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s)

    shown = mark(frank, request_id, p1s, job_count=3).json()

    assert (_marks(shown), shown["job_count"]) == (["P1S"], 3)
    assert [h["kind"] for h in shown["history"][:2]] == ["job_count_changed", "next_to_print"]


@pytest.mark.parametrize("status", ["approved", "waiting_on_filament", "printing", "done"])
def test_only_a_queued_request_or_a_started_one_waiting_on_filament_is_marked(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int, p1s: int, status: str
) -> None:
    request_id = queued(sam, frank, pla)
    put_in(frank, request_id, status)

    response = mark(frank, request_id, p1s, from_status=status)

    assert response.status_code == 403, response.text
    assert _marks(read(frank, request_id)) == []


def test_a_mark_names_the_status_it_saw(
    sam: TestClient, frank: TestClient, pla: int, p1s: int
) -> None:
    request_id = queued(sam, frank, pla)

    response = mark(frank, request_id, p1s, from_status="waiting_on_filament")

    assert response.status_code == 409, response.text


def test_a_mark_needs_a_printer_that_exists(
    sam: TestClient, frank: TestClient, pla: int
) -> None:
    request_id = queued(sam, frank, pla)

    response = mark(frank, request_id, 999)

    assert response.status_code == 422, response.text
    assert "printer_id" in response.json()["detail"]["problems"]


@pytest.mark.parametrize("count", [0, 1001])
def test_the_job_count_is_1_to_1000(
    sam: TestClient, frank: TestClient, pla: int, p1s: int, count: int
) -> None:
    request_id = queued(sam, frank, pla)

    response = mark(frank, request_id, p1s, job_count=count)

    assert response.status_code == 422, response.text
    assert _marks(read(frank, request_id)) == []


def test_requesters_viewers_and_tokens_may_not_mark(
    app: FastAPI, client: TestClient, sam: TestClient, frank: TestClient, pla: int, p1s: int
) -> None:
    request_id = queued(sam, frank, pla)
    body = {"from_status": "queued", "printer_id": p1s}

    by_sam = mark(sam, request_id, p1s)
    by_token = client.post(f"{REQUESTS}/{request_id}/next-to-print", json=body, headers=admin())

    assert (by_sam.status_code, by_token.status_code) == (403, 403)
    assert _marks(read(frank, request_id)) == []


def test_a_requester_sees_neither_the_marks_nor_may_mark(
    sam: TestClient, frank: TestClient, pla: int, p1s: int
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s, job_count=2)

    shown = read(sam, request_id)

    assert (shown["next_to_print"], shown["can_mark_next_to_print"]) == ([], False)
    assert shown["can_change_job_count"] is False
    assert shown["job_count"] == 2


def test_editors_are_offered_the_mark_and_the_count_change(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int
) -> None:
    request_id = queued(sam, frank, pla)
    draft = submitted(sam)

    shown, unapproved = read(eve, request_id), read(eve, draft["id"])

    assert (shown["can_mark_next_to_print"], shown["can_change_job_count"]) == (True, True)
    assert (unapproved["can_mark_next_to_print"], unapproved["can_change_job_count"]) == (
        False,
        False,
    )


def test_the_job_count_can_be_changed_while_the_request_is_open(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, p1s: int
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s)

    response = set_job_count(eve, request_id, 4)

    assert response.status_code == 200, response.text
    shown = response.json()
    assert shown["job_count"] == 4
    entry = shown["history"][0]
    assert (entry["kind"], entry["username"], entry["from_value"], entry["to_value"]) == (
        "job_count_changed",
        "eve",
        "1",
        "4",
    )


def test_the_same_job_count_again_changes_nothing(
    sam: TestClient, frank: TestClient, pla: int
) -> None:
    request_id = queued(sam, frank, pla)
    before = read(frank, request_id)["history"]

    shown = set_job_count(frank, request_id, 1).json()

    assert shown["history"] == before


@pytest.mark.parametrize("status", ["approved", "failed", "done", "picked_up", "cancelled"])
def test_the_job_count_is_not_changed_outside_the_printing_stage(
    sam: TestClient, frank: TestClient, pla: int, status: str
) -> None:
    request_id = queued(sam, frank, pla)
    put_in(frank, request_id, status)

    response = set_job_count(frank, request_id, 3, from_status=status)

    assert response.status_code == 403, response.text


def test_a_job_count_change_names_the_status_it_saw(
    sam: TestClient, frank: TestClient, pla: int
) -> None:
    request_id = queued(sam, frank, pla)

    response = set_job_count(frank, request_id, 3, from_status="printing")

    assert response.status_code == 409, response.text


def test_requesters_may_not_change_the_job_count(
    sam: TestClient, frank: TestClient, pla: int
) -> None:
    request_id = queued(sam, frank, pla)

    response = sam.put(
        f"{REQUESTS}/{request_id}/job-count",
        json={"from_status": "queued", "job_count": 3},
        headers=CSRF,
    )

    assert response.status_code == 403, response.text


def test_moving_to_done_failed_or_cancelled_clears_the_marks(
    sam: TestClient, frank: TestClient, pla: int, p1s: int, x1c: int
) -> None:
    done, failed, cancelled = (queued(sam, frank, pla) for _ in range(3))
    for request_id in (done, failed, cancelled):
        marked(frank, request_id, p1s)
        marked(frank, request_id, x1c)

    for request_id, steps in ((done, ["printing", "done"]), (failed, ["printing", "failed"])):
        status = "queued"
        for to_status in steps:
            body = {"from_status": status, "to_status": to_status, "note": ""}
            moved = frank.post(f"{REQUESTS}/{request_id}/moves", json=body, headers=CSRF)
            assert moved.status_code == 200, moved.text
            status = to_status
    body = {"from_status": "queued", "to_status": "cancelled", "note": "Not needed."}
    assert frank.post(f"{REQUESTS}/{cancelled}/moves", json=body, headers=CSRF).status_code == 200

    # The last request marked held both printers' marks; all three are clear now.
    assert [_marks(read(frank, r)) for r in (done, failed, cancelled)] == [[], [], []]


def test_removing_a_printer_clears_its_mark(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int, p1s: int, x1c: int
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s)
    marked(frank, request_id, x1c)

    remove_printer(app, p1s)

    assert _marks(read(frank, request_id)) == ["X1C"]


def test_reprint_starts_with_a_job_count_of_1_and_no_mark(
    sam: TestClient, frank: TestClient, pla: int, p1s: int
) -> None:
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s, job_count=5)
    for status, to_status in (("queued", "printing"), ("printing", "failed")):
        body = {"from_status": status, "to_status": to_status, "note": ""}
        assert frank.post(f"{REQUESTS}/{request_id}/moves", json=body, headers=CSRF).is_success
    choices = read(frank, request_id)["choices"]
    body = {
        "from_status": "failed",
        "to_status": "queued",
        "note": "",
        "grams": {str(c["id"]): 10 for c in choices},
    }

    response = frank.post(f"{REQUESTS}/{request_id}/moves", json=body, headers=CSRF)

    shown = response.json()
    assert (shown["attempt"], shown["job_count"], _marks(shown)) == (2, 1, [])
    assert shown["print_jobs"] == [{"attempt": 2, "jobs": []}, {"attempt": 1, "jobs": []}]
