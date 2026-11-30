"""Home Assistant's request sensor (#357): the snapshot names the request each printer's
running job belongs to, read from Print Requests through the reader wired in at start
(ADR-0009, ADR-0020)."""

import pytest
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import Feed, add_printer, finished_print, marked, queued, remove_printer
from request_helpers import person, stock

from rollcall.domain.enums import Priority, Role
from rollcall.ha.snapshot import Snapshot, take_snapshot
from rollcall.print_requests.job_requests import JOB_REQUESTS

BLACK_PLA = "000000FF"
PUBLIC_URL = "https://rollcall.example"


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
def feeds(app: FastAPI, client: TestClient) -> tuple[Feed, Feed]:
    p1s = Feed(app, add_printer(app, "P1S", "01P00A000000001"), "P1S", "01P00A000000001")
    x1c = Feed(app, add_printer(app, "X1C", "00M00A000000002"), "X1C", "00M00A000000002")
    return p1s, x1c


def snapshot(app: FastAPI, public_url: str | None = PUBLIC_URL) -> Snapshot:
    with app.state.session_factory() as session:
        return take_snapshot(session, JOB_REQUESTS, public_url)


def test_each_printer_names_the_request_its_job_is_printing(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int, feeds: tuple[Feed, Feed]
) -> None:
    p1s, x1c = feeds
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    first_start, first_end = finished_print("2000000001")
    second_start, _ = finished_print("2000000002")
    p1s.play([*first_start, *first_end, *second_start])
    # The X1C's job started with nothing marked.
    x1c.play(finished_print("3000000001")[0])

    printers = {p.printer_name: p for p in snapshot(app).printers}

    assert set(printers) == {"P1S", "X1C"}
    printing = printers["P1S"]
    assert printing.request is not None
    assert (printing.request.id, printing.request.title) == (request_id, "Lithophane lamp shade")
    assert (printing.request.requester, printing.request.priority) == ("sam", Priority.NORMAL)
    assert printing.request.progress is not None
    assert (printing.request.progress.finished, printing.request.progress.job_count) == (1, 2)
    assert printing.url == f"{PUBLIC_URL}/requests/{request_id}"
    assert (printers["X1C"].request, printers["X1C"].url) == (None, None)


def test_a_printer_names_no_request_once_its_job_ends(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int, feeds: tuple[Feed, Feed]
) -> None:
    p1s, _ = feeds
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id, job_count=2)
    start, end = finished_print("2000000001")
    p1s.play(start)
    assert snapshot(app).printers[0].request is not None

    p1s.play(end)

    assert snapshot(app).printers[0].request is None


def test_no_link_without_a_public_url(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int, feeds: tuple[Feed, Feed]
) -> None:
    p1s, _ = feeds
    marked(frank, queued(sam, frank, pla), p1s.link.printer_id)
    p1s.play(finished_print("2000000001")[0])

    printing = snapshot(app, public_url=None).printers[0]

    assert printing.request is not None
    assert printing.url is None


def test_the_app_wires_print_requests_into_home_assistant(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int, feeds: tuple[Feed, Feed]
) -> None:
    p1s, _ = feeds
    request_id = queued(sam, frank, pla)
    marked(frank, request_id, p1s.link.printer_id)
    p1s.play(finished_print("2000000001")[0])

    with app.state.session_factory() as session:
        printing = app.state.home_assistant.snapshot(session).printers[0]

    assert printing.request is not None
    assert printing.request.id == request_id


def test_a_removed_printer_is_left_out(app: FastAPI, feeds: tuple[Feed, Feed]) -> None:
    _, x1c = feeds

    remove_printer(app, x1c.link.printer_id)

    assert [p.printer_name for p in snapshot(app).printers] == ["P1S"]
