"""The Printer page names each printer's Next to print request and the current job's linked
request, with its progress badge (#353), read from Print Requests through the reader wired
in at start (ADR-0020)."""

from typing import Any

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import Feed, add_printer, finished_print, latest_job, link, marked, queued
from request_helpers import person, stock

from rollcall.domain.enums import Role
from rollcall.printer.job_report import JobReport
from rollcall.printer.link import LinkStatus

CURRENT_JOBS = "/api/v1/printers/current-jobs"
BLACK_PLA = "000000FF"


class LinksOf:
    """The app's printer links, as these feeds."""

    def __init__(self, *feeds: Feed) -> None:
        self._links = {feed.link.printer_id: feed.link for feed in feeds}

    def status(self, printer_id: int) -> LinkStatus | None:
        return None

    def job(self, printer_id: int) -> JobReport | None:
        return self._links[printer_id].job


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
def feeds(app: FastAPI) -> tuple[Feed, Feed]:
    p1s = Feed(app, add_printer(app, "P1S", "01P00A000000001"), "P1S", "01P00A000000001")
    x1c = Feed(app, add_printer(app, "X1C", "00M00A000000002"), "X1C", "00M00A000000002")
    app.state.printers = LinksOf(p1s, x1c)
    return p1s, x1c


def _by_name(user: TestClient) -> dict[str, dict[str, Any]]:
    response = user.get(CURRENT_JOBS)
    assert response.status_code == 200, response.text
    return {printer["name"]: printer for printer in response.json()}


def test_each_printer_shows_its_next_to_print_request_or_nothing(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, feeds: tuple[Feed, Feed]
) -> None:
    p1s, _ = feeds
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=3)

    shown = _by_name(eve)

    assert shown["P1S"]["next_to_print"] == {
        "id": request_id,
        "title": "Lithophane lamp shade",
        "status": "queued",
        "progress": None,
    }
    assert shown["X1C"]["next_to_print"] is None


def test_the_current_job_names_its_linked_request_with_its_badge(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, feeds: tuple[Feed, Feed]
) -> None:
    p1s, x1c = feeds
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    first_start, first_end = finished_print("2000000001")
    second_start, _ = finished_print("2000000002")
    p1s.play([*first_start, *first_end, *second_start])
    x1c.play(finished_print("3000000001")[0])

    shown = _by_name(eve)

    linked = shown["P1S"]["current_job"]["request"]
    assert linked == {
        "id": request_id,
        "title": "Lithophane lamp shade",
        "status": "printing",
        "progress": {"finished": 1, "failed": 0, "job_count": 2},
    }
    assert shown["P1S"]["next_to_print"]["progress"] == linked["progress"]
    # The X1C's job started with nothing marked.
    assert shown["X1C"]["current_job"]["request"] is None


def test_the_current_job_gives_its_print_jobs_id_so_it_can_be_linked(
    sam: TestClient, frank: TestClient, eve: TestClient, pla: int, feeds: tuple[Feed, Feed]
) -> None:
    """An unlinked running job is linked from the Printer page's current-job card (#80)."""
    _, x1c = feeds
    request_id = queued(sam, frank, pla)
    x1c.play(finished_print("3000000001")[0])
    running = latest_job(eve)

    before = _by_name(eve)["X1C"]["current_job"]
    response = link(eve, request_id, before["id"])

    assert before["id"] == running
    assert before["request"] is None
    assert response.status_code == 200, response.text
    assert _by_name(eve)["X1C"]["current_job"]["request"]["id"] == request_id
