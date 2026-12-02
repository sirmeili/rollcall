"""Each person's use on the stats endpoint (#383): a job linked to a print request is its
requester's, an unlinked job its person set by hand, else Unassigned, which also takes what a
spool held that no job accounts for (ADR-0029). Users with no use in the range are left out.

The request link lives in Print Requests, which the app wires in at start (ADR-0020)."""

from typing import Any

import pytest
from api_helpers import CSRF
from fastapi import FastAPI
from fastapi.testclient import TestClient
from printing_helpers import link, queued
from request_helpers import person, stock
from sqlalchemy.orm import Session
from test_stats import at, empty, job, received, stats

from rollcall.domain.enums import Role

BLACK_PLA = "000000FF"


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def ann(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "ann")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


@pytest.fixture
def eve(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "eve", Role.EDITOR, requester=False)


def _ids(user: TestClient) -> dict[str, int]:
    response = user.get("/api/v1/print-jobs/people")
    assert response.status_code == 200, response.text
    return {p["username"]: p["id"] for p in response.json()}


def set_person(user: TestClient, job_id: int, username: str) -> None:
    response = user.put(
        f"/api/v1/print-jobs/{job_id}/person",
        json={"user_id": _ids(user)[username]},
        headers=CSRF,
    )
    assert response.status_code == 200, response.text


def linked_to_sams_request(
    client: TestClient, token: str, sam: TestClient, frank: TestClient, job_id: int
) -> None:
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    response = link(frank, queued(sam, frank, pla), job_id)
    assert response.status_code == 200, response.text


def per_person(found: dict[str, Any]) -> dict[str | None, tuple[int, bool]]:
    """Each row's grams used and whether it is provisional, by username (None: Unassigned)."""
    return {
        (row["person"]["username"] if row["person"] else None): (
            row["grams_used"]["grams"],
            row["grams_used"]["provisional"],
        )
        for row in found["by_person"]
    }


def test_each_job_is_its_requesters_its_person_set_by_hand_or_unassigned(
    client: TestClient,
    token: str,
    db: Session,
    sam: TestClient,
    ann: TestClient,
    frank: TestClient,
    eve: TestClient,
) -> None:
    spool = received(client, token)
    requested = job(db, spool, at("2026-03-10"), ams_g=300)
    by_hand = job(db, spool, at("2026-03-11"), ams_g=120)
    job(db, spool, at("2026-03-12"), ams_g=45)
    linked_to_sams_request(client, token, sam, frank, requested)
    set_person(eve, by_hand, "ann")

    found = stats(sam)

    # The spool is still Open, so every figure is provisional. Frank and eve used nothing.
    assert per_person(found) == {"sam": (300, True), "ann": (120, True), None: (45, True)}
    # Most used first, Unassigned last.
    assert list(per_person(found)) == ["sam", "ann", None]


def test_a_linked_job_is_its_requesters_whoever_was_set_on_it_before(
    client: TestClient, token: str, db: Session, sam: TestClient, frank: TestClient
) -> None:
    spool = received(client, token)
    printed = job(db, spool, at("2026-03-10"), ams_g=300)
    set_person(frank, printed, "frank")

    linked_to_sams_request(client, token, sam, frank, printed)

    assert per_person(stats(sam)) == {"sam": (300, True)}


def test_what_a_spool_held_that_no_job_accounts_for_is_unassigned(
    client: TestClient, token: str, db: Session, sam: TestClient, frank: TestClient
) -> None:
    worn = received(client, token, weight=1000)
    printed = job(db, worn, at("2026-03-10"), ams_g=300)
    set_person(frank, printed, "sam")
    spoiled = received(client, token, weight=250)
    empty(client, worn, "2026-04-01")

    empty(client, spoiled, "2026-04-02")

    # The worn spool's job is reconciled to its full 1000 g; the spoiled one had no jobs.
    assert per_person(stats(sam)) == {"sam": (1000, False), None: (250, False)}


def test_users_with_no_use_in_the_range_are_left_out(
    client: TestClient, token: str, db: Session, sam: TestClient, frank: TestClient
) -> None:
    spool = received(client, token)
    early = job(db, spool, at("2025-12-31"), ams_g=300)
    set_person(frank, early, "sam")

    assert stats(sam)["by_person"] == []


def test_each_row_has_its_filament_cost(
    client: TestClient, token: str, db: Session, sam: TestClient, frank: TestClient
) -> None:
    priced = received(client, token, weight=1000)
    unpriced = received(client, token, weight=1000)
    response = frank.patch(
        f"/api/v1/spools/{priced}", json={"spool_price_minor": 2000}, headers=CSRF
    )
    assert response.status_code == 200, response.text
    set_person(frank, job(db, priced, at("2026-03-10"), ams_g=300), "sam")
    set_person(frank, job(db, unpriced, at("2026-03-11"), ams_g=85), "sam")

    [row] = stats(sam)["by_person"]

    assert row["person"] == {"id": _ids(frank)["sam"], "username": "sam"}
    assert row["filament_cost"] == {"known_minor": 600, "unpriced_grams": 85, "provisional": True}
