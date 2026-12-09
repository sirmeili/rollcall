"""Print jobs put in a collection directly (#419): an Editor or Admin puts a print job that
no request asked for, such as a test print, in a collection once it has ended, moves it or
takes it out. The collection's page lists it; deleting the collection takes it out.

Print jobs are set up as rows, the way the printer link leaves them (`test_stats.job`)."""

from typing import Any

import pytest
from api_helpers import CSRF, admin
from collection_helpers import COLLECTIONS, created
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from printing_helpers import link, print_jobs, queued
from request_helpers import person, stock
from sqlalchemy.orm import Session
from test_stats import at, job, received

from rollcall.domain.enums import PrintJobResult, Role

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
def spool(client: TestClient, token: str) -> int:
    return received(client, token)


def put_in(user: TestClient, collection_id: int, job_id: int, **kwargs: Any) -> Response:
    return user.put(
        f"{COLLECTIONS}/{collection_id}/print-jobs/{job_id}",
        headers={**CSRF, **kwargs.get("headers", {})},
    )


def take_out(user: TestClient, collection_id: int, job_id: int) -> Response:
    return user.delete(f"{COLLECTIONS}/{collection_id}/print-jobs/{job_id}", headers=CSRF)


def listed(user: TestClient, collection_id: int) -> list[int]:
    """The IDs of the print jobs the collection's page lists, in its order."""
    response = user.get(f"{COLLECTIONS}/{collection_id}")
    assert response.status_code == 200, response.text
    return [j["id"] for j in response.json()["print_jobs"]]


def _job(user: TestClient, job_id: int) -> dict[str, Any]:
    return next(j for j in print_jobs(user) if j["id"] == job_id)


# --- Putting in ---------------------------------------------------------------------------


def test_an_editor_puts_a_test_print_in_and_the_collection_lists_it(
    db: Session, sam: TestClient, eve: TestClient, spool: int
) -> None:
    holders = created(sam, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=42)

    response = put_in(eve, holders, printed)

    assert response.status_code == 200, response.text
    [shown] = response.json()["print_jobs"]
    assert shown["id"] == printed
    assert shown["printer_name"] == "P1S"
    assert shown["name"] == "Cable clip"
    assert shown["ended_at"].startswith("2026-03-10T12:00")
    assert shown["result"] == "finished"
    # The spool is still Open, so its grams used can still change: "about".
    assert shown["grams_used"] == {"grams": 42, "provisional": True}
    assert listed(sam, holders) == [printed]


def test_a_failed_print_job_can_be_put_in_too(db: Session, frank: TestClient, spool: int) -> None:
    holders = created(frank, "Sensor holders")["id"]
    failed = job(db, spool, at("2026-03-10"), ams_g=5, result=PrintJobResult.FAILED)

    assert put_in(frank, holders, failed).status_code == 200
    assert listed(frank, holders) == [failed]


def test_the_collection_lists_its_print_jobs_newest_first(
    db: Session, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    older = job(db, spool, at("2026-03-10"), ams_g=5)
    newer = job(db, spool, at("2026-03-11"), ams_g=5)
    put_in(frank, holders, newer)
    put_in(frank, holders, older)

    assert listed(frank, holders) == [newer, older]


def test_the_printer_page_names_the_collection_a_job_is_in(
    db: Session, sam: TestClient, frank: TestClient, spool: int
) -> None:
    holders = created(sam, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    assert _job(frank, printed)["collection"] is None

    put_in(frank, holders, printed)

    assert _job(frank, printed)["collection"] == {
        "id": holders,
        "name": "Sensor holders",
        "owner": "sam",
    }


# --- Refused ------------------------------------------------------------------------------


def test_a_running_print_job_is_refused(db: Session, frank: TestClient, spool: int) -> None:
    holders = created(frank, "Sensor holders")["id"]
    running = job(db, spool, None)

    response = put_in(frank, holders, running)

    assert response.status_code == 403, response.text
    assert "running" in response.json()["detail"]
    assert listed(frank, holders) == []


def test_a_print_job_linked_to_a_request_is_refused(
    client: TestClient, token: str, db: Session, sam: TestClient, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    assert link(frank, queued(sam, frank, pla), printed).status_code == 200

    response = put_in(frank, holders, printed)

    assert response.status_code == 403, response.text
    assert "request" in response.json()["detail"]
    assert listed(frank, holders) == []


def test_a_requester_is_refused_even_in_their_own_collection(
    db: Session, sam: TestClient, spool: int
) -> None:
    own = created(sam, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)

    response = put_in(sam, own, printed)

    assert response.status_code == 403, response.text
    assert listed(sam, own) == []


def test_a_viewer_without_requester_is_refused(
    app: FastAPI, db: Session, frank: TestClient, spool: int
) -> None:
    vic = person(app, "vic", requester=False)
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)

    assert put_in(vic, holders, printed).status_code == 403
    assert take_out(vic, holders, printed).status_code == 403


def test_a_token_is_refused(client: TestClient, db: Session, frank: TestClient, spool: int) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)

    assert put_in(client, holders, printed, headers=admin()).status_code == 403
    assert listed(frank, holders) == []


def test_an_unknown_collection_or_print_job_is_not_found(
    db: Session, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)

    assert put_in(frank, 999, printed).status_code == 404
    assert put_in(frank, holders, 999).status_code == 404
