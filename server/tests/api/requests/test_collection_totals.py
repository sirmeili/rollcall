"""A collection's totals (#420): the grams used and filament cost of the print jobs put in it
directly and of its requests' print jobs, every attempt and failed jobs included, worked out
live as the request cost is (ADR-0029). A print job on a spool with no price is counted, not
priced at zero.

Print jobs are set up as rows and given their grams by hand, as in `test_request_cost`."""

from typing import Any

import pytest
from api_helpers import CSRF, admin
from collection_helpers import COLLECTIONS, created
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import queued, read
from request_helpers import REQUESTS, person, stock
from test_request_cost import (
    BLACK_PLA,
    ENDED,
    WHITE_PETG,
    cost,
    default_price,
    linked,
    move,
    printed,
    spool_of,
    used,
)

from rollcall.domain.enums import PrintJobResult, Role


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


def put_job_in(frank: TestClient, collection_id: int, job_id: int) -> None:
    response = frank.put(f"{COLLECTIONS}/{collection_id}/print-jobs/{job_id}", headers=CSRF)
    assert response.status_code == 200, response.text


def put_request_in(user: TestClient, collection_id: int, request_id: int) -> None:
    response = user.put(
        f"{REQUESTS}/{request_id}/collection", json={"collection_id": collection_id}, headers=CSRF
    )
    assert response.status_code == 200, response.text


def totals(user: TestClient, collection_id: int) -> dict[str, Any]:
    response = user.get(f"{COLLECTIONS}/{collection_id}")
    assert response.status_code == 200, response.text
    return response.json()["totals"]


def part(
    grams: int, known: int, unpriced_jobs: int = 0, provisional: bool = True
) -> dict[str, Any]:
    return {
        "grams": grams,
        "known_minor": known,
        "unpriced_jobs": unpriced_jobs,
        "provisional": provisional,
    }


def test_totals_split_test_prints_from_requests_every_attempt_and_failed_job_included(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    # $20.00 for 1000 g: 2 cents a gram.
    default_price(frank, pla, 2000)
    spool = spool_of(app, pla)
    holders = created(sam, "Sensor holders")["id"]
    test_print = printed(app, [spool], result=PrintJobResult.FAILED, hours_ago=6)
    used(frank, test_print, spool, 15)
    put_job_in(frank, holders, test_print)
    request_id = queued(sam, frank, pla, grams=100)
    put_request_in(sam, holders, request_id)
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

    assert totals(sam, holders) == {
        "direct": part(15, 30),
        "requests": part(150, 300),
        "total": part(165, 330),
    }


def test_print_jobs_with_no_price_are_counted_beside_the_known_cost(
    app: FastAPI, client: TestClient, token: str, sam: TestClient, frank: TestClient, pla: int
) -> None:
    default_price(frank, pla, 2000)
    petg = stock(client, token, WHITE_PETG, "PETG", "received")
    priced, unpriced = spool_of(app, pla), spool_of(app, petg)
    holders = created(frank, "Sensor holders")["id"]
    # Partly unpriced: one print job with no price, whatever its priced grams.
    mixed = printed(app, [priced, unpriced], hours_ago=5)
    used(frank, mixed, priced, 100)
    used(frank, mixed, unpriced, 20)
    only_unpriced = printed(app, [unpriced], hours_ago=4)
    used(frank, only_unpriced, unpriced, 30)
    only_priced = printed(app, [priced], hours_ago=3)
    used(frank, only_priced, priced, 50)
    for job_id in (mixed, only_unpriced, only_priced):
        put_job_in(frank, holders, job_id)

    # Shown as "at least $3.00 · 2 print jobs with no price".
    assert totals(frank, holders) == {
        "direct": part(200, 300, unpriced_jobs=2),
        "requests": part(0, 0, provisional=False),
        "total": part(200, 300, unpriced_jobs=2),
    }


def test_totals_stop_being_about_once_every_spool_they_used_is_empty(
    app: FastAPI, frank: TestClient, pla: int
) -> None:
    default_price(frank, pla, 2000)
    spool = spool_of(app, pla)
    holders = created(frank, "Sensor holders")["id"]
    job = printed(app, [spool])
    used(frank, job, spool, 1000)
    put_job_in(frank, holders, job)
    assert totals(frank, holders)["total"] == part(1000, 2000)

    emptied = frank.post(
        f"/api/v1/spools/{spool}/events",
        json={"action": "empty", "occurred_at": ENDED.isoformat()},
        headers=admin(),
    )

    assert emptied.status_code == 200, emptied.text
    assert totals(frank, holders)["total"] == part(1000, 2000, provisional=False)


def test_an_empty_collection_totals_nothing(frank: TestClient) -> None:
    holders = created(frank, "Sensor holders")["id"]

    nothing = part(0, 0, provisional=False)
    assert totals(frank, holders) == {"direct": nothing, "requests": nothing, "total": nothing}


def test_a_requester_with_a_request_in_anothers_collection_sees_no_totals(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    request_id = queued(sam, frank, pla)
    put_request_in(frank, holders, request_id)

    assert read(sam, request_id)["collection"] == {
        "id": holders,
        "name": "Sensor holders",
        "can_open": False,
    }
    assert sam.get(f"{COLLECTIONS}/{holders}").status_code == 404


def test_a_print_job_still_running_adds_nothing_yet(
    app: FastAPI, sam: TestClient, frank: TestClient, pla: int
) -> None:
    default_price(frank, pla, 2000)
    spool = spool_of(app, pla)
    holders = created(sam, "Sensor holders")["id"]
    request_id = queued(sam, frank, pla, grams=100)
    put_request_in(sam, holders, request_id)
    linked(frank, request_id, printed(app, [spool], result=None))

    assert totals(sam, holders)["requests"] == part(0, 0, provisional=False)


def test_each_request_shows_its_cost_to_the_owner_other_peoples_requests_included(
    app: FastAPI, client: TestClient, token: str, sam: TestClient, frank: TestClient, pla: int
) -> None:
    default_price(frank, pla, 2000)
    petg = stock(client, token, WHITE_PETG, "PETG", "received")
    priced, unpriced = spool_of(app, pla), spool_of(app, petg)
    winnie = person(app, "winnie")
    gifts = created(winnie, "Gifts")["id"]
    # Sam's requests, put in winnie's collection by an Admin.
    clips = queued(sam, frank, pla, grams=100)
    put_request_in(frank, gifts, clips)
    job = printed(app, [priced, unpriced])
    linked(frank, clips, job)
    used(frank, job, priced, 40)
    used(frank, job, unpriced, 10)
    hooks = queued(sam, frank, pla)
    put_request_in(frank, gifts, hooks)

    listed = winnie.get(f"{COLLECTIONS}/{gifts}").json()["requests"]

    # Shown as "about $0.80" plus 10 g with no price; none until a print job has ended.
    assert {r["id"]: r["filament_cost"] for r in listed} == {
        clips: cost(80, unpriced=10),
        hooks: None,
    }
