"""The person on a print job linked to no request (#378): an Editor or Admin sets or clears
it, by whom and when is kept, and a job linked to a request refuses one, since it is always
its requester's. The captured P1S prints are fed through the printer link's report handler,
with Print Requests wired into the app's sessions as at start (ADR-0020)."""

from typing import Any

import pytest
from api_helpers import CSRF, admin
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from printing_helpers import Feed, add_printer, finished_print, latest_job, link, print_jobs, queued
from request_helpers import person, stock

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
def p1s(app: FastAPI) -> Feed:
    serial = "01P00A000000001"
    return Feed(app, add_printer(app, "P1S", serial), "P1S", serial)


@pytest.fixture
def job_id(frank: TestClient, p1s: Feed) -> int:
    """A finished print job linked to no request."""
    start, end = finished_print("2000000001")
    p1s.play([*start, *end])
    return latest_job(frank)


def _set(user: TestClient, job_id: int, user_id: int | None, **kwargs: Any) -> Response:
    return user.put(
        f"/api/v1/print-jobs/{job_id}/person",
        json={"user_id": user_id},
        headers={**CSRF, **kwargs.get("headers", {})},
    )


def _people(user: TestClient) -> dict[str, int]:
    response = user.get("/api/v1/print-jobs/people")
    assert response.status_code == 200, response.text
    return {p["username"]: p["id"] for p in response.json()}


def _job(user: TestClient, job_id: int) -> dict[str, Any]:
    return next(j for j in print_jobs(user) if j["id"] == job_id)


def test_an_unlinked_job_has_no_person(frank: TestClient, job_id: int) -> None:
    assert _job(frank, job_id)["person"] is None


def test_an_editor_sets_the_person_and_who_set_it_is_kept(
    sam: TestClient, eve: TestClient, job_id: int
) -> None:
    response = _set(eve, job_id, _people(eve)["sam"])

    assert response.status_code == 200, response.text
    shown = _job(eve, job_id)["person"]
    assert (shown["username"], shown["set_by"]) == ("sam", "eve")
    assert shown["set_at"] is not None
    assert response.json()["person"] == shown


def test_an_admin_clears_the_person(sam: TestClient, frank: TestClient, job_id: int) -> None:
    _set(frank, job_id, _people(frank)["sam"])

    response = _set(frank, job_id, None)

    assert response.status_code == 200, response.text
    assert _job(frank, job_id)["person"] is None


def test_the_person_can_be_changed(
    sam: TestClient, eve: TestClient, frank: TestClient, job_id: int
) -> None:
    people = _people(eve)
    _set(eve, job_id, people["sam"])

    _set(frank, job_id, people["eve"])

    shown = _job(frank, job_id)["person"]
    assert (shown["username"], shown["set_by"]) == ("eve", "frank")


def test_a_viewer_is_refused(sam: TestClient, frank: TestClient, job_id: int) -> None:
    response = _set(sam, job_id, _people(frank)["sam"])

    assert response.status_code == 403, response.text
    assert _job(frank, job_id)["person"] is None


def test_a_viewer_cannot_list_the_people(sam: TestClient) -> None:
    assert sam.get("/api/v1/print-jobs/people").status_code == 403


def test_a_token_is_refused_since_it_names_no_one_to_record(
    client: TestClient, sam: TestClient, frank: TestClient, job_id: int
) -> None:
    response = _set(client, job_id, _people(frank)["sam"], headers=admin())

    assert response.status_code == 403, response.text


def test_a_job_linked_to_a_request_refuses_a_person(
    sam: TestClient, frank: TestClient, client: TestClient, token: str, job_id: int
) -> None:
    pla = stock(client, token, BLACK_PLA, "PLA", "received")
    request_id = queued(sam, frank, pla)
    assert link(frank, request_id, job_id).status_code == 200

    response = _set(frank, job_id, _people(frank)["frank"])

    assert response.status_code == 409, response.text
    assert "request" in response.json()["detail"]
    assert _job(frank, job_id)["person"] is None


def test_an_unknown_job_is_not_found(sam: TestClient, frank: TestClient) -> None:
    assert _set(frank, 999, _people(frank)["sam"]).status_code == 404


def test_an_unknown_or_disabled_user_is_refused(
    app: FastAPI, sam: TestClient, frank: TestClient, job_id: int
) -> None:
    sam_id = _people(frank)["sam"]
    disabled = frank.patch(f"/api/v1/users/{sam_id}", json={"disabled": True}, headers=CSRF)
    assert disabled.status_code == 200, disabled.text

    gone = _set(frank, job_id, 999)
    off = _set(frank, job_id, sam_id)

    assert (gone.status_code, off.status_code) == (422, 422)
    assert "sam" not in _people(frank)
