"""What becomes of a request's Next to print marks and its job count (#353), and who sees them.
Marking and changing the count are tested in `server-rs/tests/next_to_print.rs`."""

from typing import Any

import pytest
from api_helpers import CSRF
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import (
    add_printer,
    marked,
    queued,
    read,
    remove_printer,
)
from request_helpers import REQUESTS, person, stock, submitted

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
