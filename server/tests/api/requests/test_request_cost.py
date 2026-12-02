"""Filament cost on a print request and its print jobs (#385): each job's reconciled grams
used priced at each spool's cost per gram, as Stats prices them, and the request's adding up
every job of every attempt. Print Requests reads the job costs from Inventory (ADR-0014).

Print jobs are set up as rows, the way the printer link leaves them, linked through the API,
and given their grams by hand so the figures are exact."""

from datetime import UTC, datetime, timedelta
from typing import Any

import pytest
from api_helpers import CSRF, admin
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import link, queued, read
from request_helpers import REQUESTS, person, stock
from sqlalchemy import select

from rollcall.db.models import Spool
from rollcall.db.print_job_models import PrintJob, PrintJobSlot
from rollcall.domain.enums import PrintJobResult, Role

BLACK_PLA = "000000FF"
WHITE_PETG = "FFFFFFFF"
ENDED = datetime(2026, 3, 10, 12, tzinfo=UTC)


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


@pytest.fixture
def pla(client: TestClient, token: str) -> int:
    """A product with one Received 1 kg spool."""
    return stock(client, token, BLACK_PLA, "PLA", "received")


def spool_of(app: FastAPI, product_id: int) -> int:
    with app.state.session_factory() as session:
        found = session.scalar(select(Spool.id).where(Spool.product_id == product_id))
        assert found is not None
        return found


def default_price(frank: TestClient, product_id: int, minor: int) -> None:
    response = frank.patch(
        f"/api/v1/products/{product_id}", json={"default_price_minor": minor}, headers=CSRF
    )
    assert response.status_code == 200, response.text


def printed(
    app: FastAPI,
    spool_ids: list[int],
    *,
    result: PrintJobResult | None = PrintJobResult.FINISHED,
    hours_ago: int = 1,
) -> int:
    """A print job that used the spools, one slot each; still running when `result` is
    None. Its ID."""
    ended = ENDED - timedelta(hours=hours_ago)
    with app.state.session_factory() as session:
        job = PrintJob(
            printer_name="P1S",
            task_id=f"task-{ended.timestamp()}-{spool_ids}",
            name="Cable clip",
            started_at=ended - timedelta(hours=1),
            ended_at=ended if result is not None else None,
            result=result,
        )
        for tray, spool_id in enumerate(spool_ids):
            job.slots.append(PrintJobSlot(ams_index=0, tray_index=tray, spool_id=spool_id))
        session.add(job)
        session.commit()
        return job.id


def used(frank: TestClient, job_id: int, spool_id: int, grams: int) -> None:
    """Set the grams the job used on the spool by hand."""
    response = frank.put(
        f"/api/v1/print-jobs/{job_id}/usage/{spool_id}", json={"grams": grams}, headers=CSRF
    )
    assert response.status_code == 200, response.text


def linked(frank: TestClient, request_id: int, job_id: int, from_status: str = "queued") -> None:
    response = link(frank, request_id, job_id, from_status)
    assert response.status_code == 200, response.text


def move(frank: TestClient, request_id: int, from_status: str, to_status: str, **body: Any) -> None:
    response = frank.post(
        f"{REQUESTS}/{request_id}/moves",
        json={"from_status": from_status, "to_status": to_status, "note": "", **body},
        headers=CSRF,
    )
    assert response.status_code == 200, response.text


def cost(known: int, unpriced: int = 0, provisional: bool = True) -> dict[str, Any]:
    return {"known_minor": known, "unpriced_grams": unpriced, "provisional": provisional}


def job_costs(request: dict[str, Any]) -> dict[int, dict[str, Any] | None]:
    """Each print job's filament cost, by job ID, over every attempt."""
    return {
        job["id"]: job["filament_cost"]
        for attempt in request["print_jobs"]
        for job in attempt["jobs"]
    }


def test_a_requests_cost_adds_up_every_job_of_every_attempt_failed_ones_and_reprints_too(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    # $20.00 for 1000 g: 2 cents a gram.
    default_price(frank, pla, 2000)
    spool = spool_of(app, pla)
    request_id = queued(sam, frank, pla, grams=100)
    failed = printed(app, [spool], result=PrintJobResult.FAILED, hours_ago=3)
    linked(frank, request_id, failed)
    used(frank, failed, spool, 40)
    move(frank, request_id, "queued", "printing")
    move(frank, request_id, "printing", "failed")
    [choice] = read(frank, request_id)["choices"]
    move(frank, request_id, "failed", "queued", grams={str(choice["id"]): 100})
    reprinted = printed(app, [spool])
    linked(frank, request_id, reprinted)
    used(frank, reprinted, spool, 110)

    shown = read(frank, request_id)

    assert [a["attempt"] for a in shown["print_jobs"]] == [2, 1]
    assert job_costs(shown) == {reprinted: cost(220), failed: cost(80)}
    assert shown["filament_cost"] == cost(300)


def test_a_jobs_grams_on_an_unpriced_spool_are_counted_apart_never_as_free(
    app: FastAPI, client: TestClient, token: str, sam: TestClient, frank: TestClient, pla: int
) -> None:
    default_price(frank, pla, 2000)
    petg = stock(client, token, WHITE_PETG, "PETG", "received")
    priced, unpriced = spool_of(app, pla), spool_of(app, petg)
    request_id = queued(sam, frank, pla, grams=100)
    job = printed(app, [priced, unpriced])
    linked(frank, request_id, job)
    used(frank, job, priced, 710)
    used(frank, job, unpriced, 85)

    shown = read(frank, request_id)

    # Shown as "$14.20 + 85 g with no price".
    assert job_costs(shown) == {job: cost(1420, 85)}
    assert shown["filament_cost"] == cost(1420, 85)


def test_a_cost_stops_being_provisional_once_every_spool_it_used_is_empty(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    default_price(frank, pla, 2000)
    spool = spool_of(app, pla)
    request_id = queued(sam, frank, pla, grams=100)
    job = printed(app, [spool])
    linked(frank, request_id, job)
    used(frank, job, spool, 1000)

    emptied = frank.post(
        f"/api/v1/spools/{spool}/events",
        json={"action": "empty", "occurred_at": ENDED.isoformat()},
        headers=admin(),
    )

    assert emptied.status_code == 200, emptied.text
    shown = read(frank, request_id)
    assert job_costs(shown) == {job: cost(2000, provisional=False)}
    assert shown["filament_cost"] == cost(2000, provisional=False)


def test_other_jobs_on_the_same_spool_dont_count_toward_the_request(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    default_price(frank, pla, 2000)
    spool = spool_of(app, pla)
    request_id = queued(sam, frank, pla, grams=100)
    other = printed(app, [spool], hours_ago=5)
    used(frank, other, spool, 300)
    job = printed(app, [spool])
    linked(frank, request_id, job)
    used(frank, job, spool, 50)

    shown = read(frank, request_id)

    assert job_costs(shown) == {job: cost(100)}
    assert shown["filament_cost"] == cost(100)


def test_a_running_job_has_no_cost_yet_nor_a_request_with_no_ended_job(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    running = printed(app, [spool_of(app, pla)], result=None)
    linked(frank, request_id, running)

    shown = read(frank, request_id)

    assert job_costs(shown) == {running: None}
    assert shown["filament_cost"] is None


def test_an_ended_job_that_used_no_known_spool_costs_nothing(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    request_id = queued(sam, frank, pla, grams=100)
    job = printed(app, [])
    linked(frank, request_id, job)

    shown = read(frank, request_id)

    assert job_costs(shown) == {job: cost(0, provisional=False)}
    assert shown["filament_cost"] == cost(0, provisional=False)


def test_the_requester_sees_the_costs_but_not_the_grams(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    default_price(frank, pla, 2000)
    spool = spool_of(app, pla)
    request_id = queued(sam, frank, pla, grams=100)
    job = printed(app, [spool])
    linked(frank, request_id, job)
    used(frank, job, spool, 50)

    shown = read(sam, request_id)

    [[seen]] = [a["jobs"] for a in shown["print_jobs"]]
    assert (seen["usage"], seen["filament_cost"]) == (None, cost(100))
    assert shown["filament_cost"] == cost(100)
