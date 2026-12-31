"""Print jobs put in a collection directly (#419): an Editor or Admin puts a print job that
no request asked for, such as a test print, in a collection once it has ended, moves it or
takes it out. The collection's page lists it; deleting the collection takes it out.

Print jobs are set up as rows, the way the printer link leaves them (`print_job_helpers.job`)."""

from datetime import datetime
from typing import Any

import pytest
from api_helpers import CSRF, admin
from collection_helpers import COLLECTIONS, created, names, user_id
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from print_job_helpers import at, job, received
from printing_helpers import link, print_jobs, queued
from request_helpers import person, stock
from sqlalchemy.orm import Session

from rollcall.db.request_models import Collection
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


# --- Moving and taking out ----------------------------------------------------------------


def test_a_print_job_is_in_at_most_one_collection_so_putting_it_in_another_moves_it(
    db: Session, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    gifts = created(frank, "Gifts")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(frank, holders, printed)

    response = put_in(frank, gifts, printed)

    assert response.status_code == 200, response.text
    assert listed(frank, gifts) == [printed]
    assert listed(frank, holders) == []


def test_putting_it_in_the_same_collection_again_changes_nothing(
    db: Session, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(frank, holders, printed)

    assert put_in(frank, holders, printed).status_code == 200
    assert listed(frank, holders) == [printed]


def test_an_editor_takes_a_print_job_out(
    db: Session, sam: TestClient, eve: TestClient, spool: int
) -> None:
    holders = created(sam, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(eve, holders, printed)

    response = take_out(eve, holders, printed)

    assert response.status_code == 200, response.text
    assert response.json()["print_jobs"] == []
    assert _job(eve, printed)["collection"] is None


def test_taking_out_a_print_job_that_is_not_in_the_collection_is_not_found(
    db: Session, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    gifts = created(frank, "Gifts")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(frank, gifts, printed)

    assert take_out(frank, holders, printed).status_code == 404
    assert take_out(frank, holders, 999).status_code == 404
    assert listed(frank, gifts) == [printed]


def test_a_requester_may_not_take_a_print_job_out_of_their_own_collection(
    db: Session, sam: TestClient, frank: TestClient, spool: int
) -> None:
    own = created(sam, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(frank, own, printed)

    assert take_out(sam, own, printed).status_code == 403
    assert listed(sam, own) == [printed]


# --- Its person ---------------------------------------------------------------------------


def _set_person(user: TestClient, job_id: int, user_id: int | None) -> Response:
    return user.put(f"/api/v1/print-jobs/{job_id}/person", json={"user_id": user_id}, headers=CSRF)


def test_putting_it_in_clears_its_person_set_by_hand(
    app: FastAPI, db: Session, sam: TestClient, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    assert _set_person(frank, printed, user_id(app, "sam")).status_code == 200

    put_in(frank, holders, printed)

    assert _job(frank, printed)["person"] is None


def test_a_person_is_refused_while_it_is_in_a_collection(
    app: FastAPI, db: Session, sam: TestClient, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(frank, holders, printed)

    response = _set_person(frank, printed, user_id(app, "sam"))

    assert response.status_code == 409, response.text
    assert "collection" in response.json()["detail"]
    assert _job(frank, printed)["person"] is None


def test_once_taken_out_a_person_can_be_set_again(
    app: FastAPI, db: Session, sam: TestClient, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(frank, holders, printed)
    take_out(frank, holders, printed)

    assert _set_person(frank, printed, user_id(app, "sam")).status_code == 200


# --- Linking it to a request afterwards ---------------------------------------------------


def test_linking_it_to_a_request_afterwards_takes_it_out(
    client: TestClient, token: str, db: Session, sam: TestClient, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(frank, holders, printed)
    pla = stock(client, token, BLACK_PLA, "PLA", "received")

    response = link(frank, queued(sam, frank, pla), printed)

    assert response.status_code == 200, response.text
    assert listed(frank, holders) == []
    assert _job(frank, printed)["collection"] is None


# --- Deleting the collection --------------------------------------------------------------


def test_deleting_the_collection_takes_its_print_jobs_out_and_keeps_them(
    db: Session, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2026-03-10"), ams_g=5)
    put_in(frank, holders, printed)

    assert frank.delete(f"{COLLECTIONS}/{holders}", headers=CSRF).status_code == 204

    assert _job(frank, printed)["collection"] is None
    # It can go in another collection.
    assert put_in(frank, created(frank, "Gifts")["id"], printed).status_code == 200


# --- Last activity ------------------------------------------------------------------------


def _activity(user: TestClient, collection_id: int) -> datetime:
    response = user.get(f"{COLLECTIONS}/{collection_id}")
    assert response.status_code == 200, response.text
    return datetime.fromisoformat(response.json()["last_activity"])


def _made_long_ago(db: Session, collection_id: int) -> None:
    found = db.get(Collection, collection_id)
    assert found is not None
    found.created_at = at("2026-01-01")
    db.commit()


def test_putting_a_print_job_in_is_activity(db: Session, frank: TestClient, spool: int) -> None:
    holders = created(frank, "Sensor holders")["id"]
    gifts = created(frank, "Gifts")["id"]
    _made_long_ago(db, holders)
    # Ended before the collection was made, so only putting it in is new.
    printed = job(db, spool, at("2025-12-01"), ams_g=5)
    assert names(frank) == ["Gifts", "Sensor holders"]

    put_in(frank, holders, printed)

    assert _activity(frank, holders) > _activity(frank, gifts)
    assert names(frank) == ["Sensor holders", "Gifts"]


def test_the_end_of_a_print_job_in_it_is_activity(
    db: Session, frank: TestClient, spool: int
) -> None:
    holders = created(frank, "Sensor holders")["id"]
    printed = job(db, spool, at("2099-01-01"), ams_g=5)
    put_in(frank, holders, printed)

    assert _activity(frank, holders) == at("2099-01-01")


def test_taking_a_print_job_out_is_not_activity(db: Session, frank: TestClient, spool: int) -> None:
    holders = created(frank, "Sensor holders")["id"]
    _made_long_ago(db, holders)
    printed = job(db, spool, at("2025-12-01"), ams_g=5)
    put_in(frank, holders, printed)
    take_out(frank, holders, printed)

    assert _activity(frank, holders) == at("2026-01-01")
