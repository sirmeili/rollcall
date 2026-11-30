"""Moving an approved print request along by hand: Queued or Waiting on Filament, Printing,
Done or Failed, Reprint, and Picked Up."""

from typing import Any

import pytest
from api_helpers import admin, bearer
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, move, person, put_in, submitted

from rollcall.domain.enums import Role

# The moves from Submitted that reach each status, one way. Approve with nothing in stock
# moves on by itself to Waiting on Filament.
ROUTE = {
    "waiting_on_filament": ["approved"],
    "queued": ["approved", "queued"],
    "printing": ["approved", "queued", "printing"],
    "done": ["approved", "queued", "printing", "done"],
    "failed": ["approved", "queued", "printing", "failed"],
}

ADMIN_MOVES = [
    ("approved", "queued"),
    ("approved", "waiting_on_filament"),
    ("waiting_on_filament", "queued"),
    ("queued", "printing"),
    ("printing", "done"),
    ("printing", "failed"),
]
# Reprint, which holds filament and picks its landing, is in test_releasing_and_reprinting.


@pytest.fixture
def sam(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "sam")


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


def _read(user: TestClient, request_id: int) -> dict[str, Any]:
    return user.get(f"{REQUESTS}/{request_id}").json()


def _moved_to(admin_user: TestClient, request_id: int, status: str) -> None:
    """Move a Submitted request to `status` by its route. A request only passes through
    Approved now, so it is put there straight."""
    if status == "approved":
        put_in(admin_user, request_id, status)
        return
    at = "submitted"
    for to_status in ROUTE[status]:
        response = move(admin_user, request_id, at, to_status)
        assert response.status_code == 200, response.text
        at = response.json()["status"]


def _in(sam: TestClient, frank: TestClient, status: str) -> int:
    """A request of sam's, moved to `status`."""
    created = submitted(sam)
    _moved_to(frank, created["id"], status)
    return created["id"]


@pytest.mark.parametrize(("from_status", "to_status"), ADMIN_MOVES)
def test_an_admin_moves_a_request_along_with_an_optional_note(
    sam: TestClient, frank: TestClient, from_status: str, to_status: str
) -> None:
    request_id = _in(sam, frank, from_status)

    response = move(frank, request_id, from_status, to_status, "  On the A1.  ")

    assert response.status_code == 200, response.text
    read = _read(sam, request_id)
    assert read["status"] == to_status
    entry = read["history"][0]
    assert entry["at"]
    assert (
        entry["kind"],
        entry["username"],
        entry["from_value"],
        entry["to_value"],
        entry["note"],
    ) == ("status_changed", "frank", from_status, to_status, "On the A1.")


@pytest.mark.parametrize(("from_status", "to_status"), ADMIN_MOVES)
def test_a_move_along_needs_no_note(
    sam: TestClient, frank: TestClient, from_status: str, to_status: str
) -> None:
    request_id = _in(sam, frank, from_status)

    assert move(frank, request_id, from_status, to_status).status_code == 200
    assert _read(sam, request_id)["history"][0]["note"] is None


@pytest.mark.parametrize(("from_status", "to_status"), ADMIN_MOVES)
def test_requesters_and_viewers_do_not_move_a_request_along(
    app: FastAPI, sam: TestClient, frank: TestClient, from_status: str, to_status: str
) -> None:
    request_id = _in(sam, frank, from_status)
    maya = person(app, "maya")
    viewer = person(app, "vic", requester=False)

    assert move(sam, request_id, from_status, to_status).status_code == 403
    assert move(maya, request_id, from_status, to_status).status_code == 404
    assert move(viewer, request_id, from_status, to_status).status_code == 403
    assert _read(sam, request_id)["status"] == from_status


def test_the_requester_marks_a_done_request_picked_up(sam: TestClient, frank: TestClient) -> None:
    request_id = _in(sam, frank, "done")

    response = move(sam, request_id, "done", "picked_up", "Thanks!")

    assert response.status_code == 200, response.text
    entry = _read(sam, request_id)["history"][0]
    assert (entry["username"], entry["from_value"], entry["to_value"], entry["note"]) == (
        "sam",
        "done",
        "picked_up",
        "Thanks!",
    )
    assert response.json()["status"] == "picked_up"


def test_a_former_requester_still_marks_their_request_picked_up(
    client: TestClient, sam: TestClient, frank: TestClient
) -> None:
    request_id = _in(sam, frank, "done")
    client.patch("/api/v1/users/1", json={"requester": False}, headers=admin())

    assert _read(sam, request_id)["moves"] == [
        {"to_status": "picked_up", "reason_required": False, "photos": False}
    ]
    assert move(sam, request_id, "done", "picked_up").status_code == 200


def test_an_admin_marks_a_done_request_picked_up(sam: TestClient, frank: TestClient) -> None:
    request_id = _in(sam, frank, "done")

    assert move(frank, request_id, "done", "picked_up").status_code == 200
    entry = _read(sam, request_id)["history"][0]
    assert (entry["username"], entry["to_value"], entry["note"]) == ("frank", "picked_up", None)


def test_no_one_else_marks_a_request_picked_up(
    app: FastAPI, sam: TestClient, frank: TestClient
) -> None:
    request_id = _in(sam, frank, "done")
    maya = person(app, "maya")
    viewer = person(app, "vic", requester=False)

    assert move(maya, request_id, "done", "picked_up").status_code == 404
    assert move(viewer, request_id, "done", "picked_up").status_code == 403
    assert _read(sam, request_id)["status"] == "done"


# --- Editors run printing --------------------------------------------------------------------

# Every move from Queued onwards, Reprint among them.
PRINTING_MOVES = [
    ("queued", "printing"),
    ("printing", "done"),
    ("printing", "failed"),
    ("failed", "queued"),
    ("done", "picked_up"),
]


@pytest.mark.parametrize(("from_status", "to_status"), PRINTING_MOVES)
def test_an_editor_runs_the_printing_stage_and_is_recorded_making_each_move(
    app: FastAPI, sam: TestClient, frank: TestClient, from_status: str, to_status: str
) -> None:
    request_id = _in(sam, frank, from_status)
    eddie = person(app, "eddie", Role.EDITOR, requester=False)

    response = move(eddie, request_id, from_status, to_status, "On the P1S.")

    assert response.status_code == 200, response.text
    entry = _read(sam, request_id)["history"][0]
    # Reprint with nothing in stock lands on Waiting on Filament.
    landed = "waiting_on_filament" if from_status == "failed" else to_status
    assert (entry["username"], entry["from_value"], entry["to_value"], entry["note"]) == (
        "eddie",
        from_status,
        landed,
        "On the P1S.",
    )


def test_an_editor_cancels_a_failed_request_with_a_reason(
    app: FastAPI, sam: TestClient, frank: TestClient
) -> None:
    request_id = _in(sam, frank, "failed")
    eddie = person(app, "eddie", Role.EDITOR, requester=False)

    refused = move(eddie, request_id, "failed", "cancelled", "  ")
    response = move(eddie, request_id, "failed", "cancelled", "Not worth another try.")

    assert refused.status_code == 422
    assert response.status_code == 200, response.text
    entry = _read(sam, request_id)["history"][0]
    assert (entry["username"], entry["to_value"], entry["note"]) == (
        "eddie",
        "cancelled",
        "Not worth another try.",
    )


# Approve, Reject and the rest before Queued, and Cancel before printing, stay an Admin's.
ADMINS_ONLY = [
    ("approved", "queued"),
    ("approved", "waiting_on_filament"),
    ("waiting_on_filament", "queued"),
    *((status, "cancelled") for status in ("approved", "waiting_on_filament", "queued")),
]


@pytest.mark.parametrize(("from_status", "to_status"), ADMINS_ONLY)
def test_an_editor_makes_no_move_before_printing(
    app: FastAPI, sam: TestClient, frank: TestClient, from_status: str, to_status: str
) -> None:
    request_id = _in(sam, frank, from_status)
    eddie = person(app, "eddie", Role.EDITOR, requester=True)

    assert move(eddie, request_id, from_status, to_status, "x").status_code == 403
    assert _read(sam, request_id)["status"] == from_status


@pytest.mark.parametrize(("from_status", "to_status"), PRINTING_MOVES)
def test_viewers_requesters_and_viewer_tokens_do_not_run_printing(
    app: FastAPI,
    client: TestClient,
    sam: TestClient,
    frank: TestClient,
    from_status: str,
    to_status: str,
) -> None:
    request_id = _in(sam, frank, from_status)
    maya = person(app, "maya")
    viewer = person(app, "vic", requester=False)
    made = client.post("/api/v1/tokens", json={"name": "Script", "role": "viewer"}, headers=admin())
    body = {"from_status": from_status, "to_status": to_status, "grams": {}}

    by_token = client.post(
        f"{REQUESTS}/{request_id}/moves", json=body, headers=bearer(made.json()["token"])
    )

    assert by_token.status_code == 403
    assert move(maya, request_id, from_status, to_status).status_code == 404
    assert move(viewer, request_id, from_status, to_status).status_code == 403
    if (from_status, to_status) != ("done", "picked_up"):
        assert move(sam, request_id, from_status, to_status).status_code == 403
    assert _read(sam, request_id)["status"] == from_status


# --- Reprints and attempts -------------------------------------------------------------------


def test_a_new_request_is_its_first_attempt(sam: TestClient) -> None:
    created = submitted(sam)

    assert created["attempt"] == 1


def test_a_reprint_keeps_the_request_and_counts_another_attempt(
    sam: TestClient, frank: TestClient
) -> None:
    request_id = _in(sam, frank, "failed")
    assert _read(sam, request_id)["attempt"] == 1

    response = move(frank, request_id, "failed", "queued", "Bed adhesion.")

    # With nothing in stock, it waits for filament.
    assert response.status_code == 200
    read = response.json()
    assert (read["id"], read["status"], read["attempt"]) == (request_id, "waiting_on_filament", 2)
    entry = read["history"][0]
    assert (entry["kind"], entry["from_value"], entry["to_value"], entry["note"]) == (
        "status_changed",
        "failed",
        "waiting_on_filament",
        "Bed adhesion.",
    )


def test_two_reprints_make_attempt_three(sam: TestClient, frank: TestClient) -> None:
    request_id = _in(sam, frank, "failed")
    move(frank, request_id, "failed", "queued")
    for to_status in ("queued", "printing", "failed", "queued"):
        assert _read(sam, request_id)["attempt"] == 2
        at = _read(sam, request_id)["status"]
        assert move(frank, request_id, at, to_status).status_code == 200

    assert _read(sam, request_id)["attempt"] == 3


def test_queueing_an_approved_request_is_not_a_reprint(sam: TestClient, frank: TestClient) -> None:
    request_id = _in(sam, frank, "approved")
    move(frank, request_id, "approved", "waiting_on_filament")
    move(frank, request_id, "waiting_on_filament", "queued")

    assert _read(sam, request_id)["attempt"] == 1


# --- The moves offered ------------------------------------------------------------------------

CANCEL = {"to_status": "cancelled", "reason_required": True, "photos": False}
ADMIN_OFFERS = {
    "approved": ["queued", "waiting_on_filament"],
    "waiting_on_filament": ["queued"],
    "queued": ["printing"],
    "printing": ["done", "failed"],
    "done": ["picked_up"],
    "failed": ["queued"],
}
CANCELLABLE = {"approved", "waiting_on_filament", "queued", "failed"}


@pytest.mark.parametrize(("status", "offered"), ADMIN_OFFERS.items())
def test_the_detail_offers_an_admin_the_next_steps_main_one_first(
    sam: TestClient, frank: TestClient, status: str, offered: list[str]
) -> None:
    request_id = _in(sam, frank, status)

    moves = _read(frank, request_id)["moves"]

    steps = [{"to_status": to, "reason_required": False, "photos": to == "done"} for to in offered]
    assert moves == steps + ([CANCEL] if status in CANCELLABLE else [])


@pytest.mark.parametrize("status", ["approved", "waiting_on_filament", "queued", "printing"])
def test_the_detail_offers_the_requester_only_cancel_before_done(
    sam: TestClient, frank: TestClient, status: str
) -> None:
    request_id = _in(sam, frank, status)

    cancel = [{"to_status": "cancelled", "reason_required": False, "photos": False}]
    assert _read(sam, request_id)["moves"] == ([] if status == "printing" else cancel)


def test_the_detail_offers_the_requester_and_an_editor_picked_up_once_done(
    app: FastAPI, sam: TestClient, frank: TestClient
) -> None:
    request_id = _in(sam, frank, "done")
    dana = person(app, "dana", Role.EDITOR)

    picked_up = [{"to_status": "picked_up", "reason_required": False, "photos": False}]
    assert _read(sam, request_id)["moves"] == picked_up
    assert _read(dana, request_id)["moves"] == picked_up


def test_a_picked_up_request_has_no_moves_left(sam: TestClient, frank: TestClient) -> None:
    request_id = _in(sam, frank, "done")
    move(sam, request_id, "done", "picked_up")

    assert _read(frank, request_id)["moves"] == []
    assert _read(sam, request_id)["moves"] == []
