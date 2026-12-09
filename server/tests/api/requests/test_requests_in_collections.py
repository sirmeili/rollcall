"""Requests in collections (#417): putting a request in a collection from the request form,
request edit or its own route, moving it and taking it out, who may, its request history,
the Collection page's requests, request detail's collection, and last activity."""

from datetime import UTC, datetime, timedelta
from typing import Any

from api_helpers import CSRF, admin, bearer, signed_in
from collection_helpers import COLLECTIONS, created, names, problems
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from printing_helpers import link
from request_helpers import (
    REQUESTS,
    edit,
    move,
    person,
    put_in,
    request_body,
    submit,
    submitted,
)
from sqlalchemy import select
from sqlalchemy.orm import Session
from test_stats import at, job, received

from rollcall.db.models import User
from rollcall.db.request_models import Collection
from rollcall.domain.enums import Role


def place(user: TestClient, request_id: int, collection_id: int | None) -> Response:
    """Put the request in the collection from its own route, move it, or take it out."""
    return user.put(
        f"{REQUESTS}/{request_id}/collection", json={"collection_id": collection_id}, headers=CSRF
    )


def _history(user: TestClient, request_id: int) -> list[dict[str, Any]]:
    """The request's collection entries, oldest first."""
    entries = user.get(f"{REQUESTS}/{request_id}").json()["history"]
    return [e for e in reversed(entries) if e["kind"].startswith("collection")]


# --- Putting a request in from the request form -----------------------------------------


def test_a_requester_puts_a_new_request_in_their_own_collection(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    holders = created(sam, "Sensor holders")

    made = submitted(sam, collection_id=holders["id"])

    assert made["collection"] == {
        "id": holders["id"],
        "name": "Sensor holders",
        "can_open": True,
    }
    [entry] = _history(sam, made["id"])
    assert entry["kind"] == "collection_added"
    assert entry["to_collection"] == "Sensor holders"
    assert entry["from_collection"] is None
    assert entry["username"] == "sam"


def test_a_request_submitted_with_no_collection_is_in_none(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")

    made = submitted(sam)

    assert made["collection"] is None
    assert _history(sam, made["id"]) == []


def test_a_requester_may_not_put_a_request_in_someone_elses_collection(
    app: FastAPI, client: TestClient
) -> None:
    theirs = created(person(app, "maya"), "Maya's")
    sam = person(app, "sam")

    for collection_id in (theirs["id"], 999):
        refused = submit(sam, collection_id=collection_id)

        assert problems(refused) == {"collection_id": "Choose one of your collections."}


# --- Request edit -----------------------------------------------------------------------


def test_request_edit_moves_a_request_and_takes_it_out(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    second = created(sam, "Second")
    made = submitted(sam, collection_id=first["id"])

    moved = edit(sam, made["id"], collection_id=second["id"])
    assert moved.status_code == 200, moved.text
    assert moved.json()["collection"]["name"] == "Second"
    taken_out = edit(sam, made["id"], collection_id=None)
    assert taken_out.json()["collection"] is None

    kinds = [
        (e["kind"], e["from_collection"], e["to_collection"]) for e in _history(sam, made["id"])
    ]
    assert kinds == [
        ("collection_added", None, "First"),
        ("collection_moved", "First", "Second"),
        ("collection_removed", "Second", None),
    ]


def test_an_edit_that_leaves_the_collection_out_or_unchanged_keeps_it(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    made = submitted(sam, collection_id=first["id"])

    left_out = edit(sam, made["id"], title="Renamed")
    assert "collection_id" not in request_body()
    same = edit(sam, made["id"], collection_id=first["id"])

    assert left_out.json()["collection"]["name"] == "First"
    assert same.json()["collection"]["name"] == "First"
    assert len(_history(sam, made["id"])) == 1


# --- Its own route: putting any request in, moving it, taking it out --------------------


def test_a_requester_moves_their_request_later_from_its_own_route(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    made = submitted(sam)
    put_in(sam, made["id"], "queued")

    moved = place(sam, made["id"], first["id"])

    assert moved.status_code == 200, moved.text
    assert moved.json()["collection"]["name"] == "First"
    assert place(sam, made["id"], None).json()["collection"] is None


def test_editors_and_admins_put_any_request_in_any_collection(
    app: FastAPI, client: TestClient
) -> None:
    maya = person(app, "maya")
    theirs = created(maya, "Maya's")
    sam = person(app, "sam")
    made = submitted(sam)

    for role in (Role.EDITOR, Role.ADMIN):
        staff = signed_in(app, role)
        mine = created(staff, f"{role.value}'s")

        assert place(staff, made["id"], mine["id"]).json()["collection"]["name"] == mine["name"]
        assert place(staff, made["id"], theirs["id"]).json()["collection"]["name"] == "Maya's"
        assert place(staff, made["id"], None).json()["collection"] is None

    entry = _history(sam, made["id"])[0]
    assert entry["username"] == "editor-user"


def test_a_requester_may_not_place_someone_elses_request(app: FastAPI, client: TestClient) -> None:
    maya = person(app, "maya")
    theirs = submitted(maya)
    sam = person(app, "sam")
    mine = created(sam, "Mine")

    assert place(sam, theirs["id"], mine["id"]).status_code == 404


def test_a_requester_without_requester_may_not_place_their_request(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    sam = person(app, "sam")
    made = submitted(sam, collection_id=created(sam, "Mine")["id"])
    found = db.scalar(select(User).where(User.username == "sam"))
    assert found is not None
    found.requester = False
    db.commit()

    assert place(sam, made["id"], None).status_code == 403
    assert sam.get(f"{REQUESTS}/{made['id']}").json()["can_change_collection"] is False


def test_who_may_change_a_requests_collection_is_on_the_request(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    made = submitted(sam)
    viewer = signed_in(app, Role.VIEWER)

    assert sam.get(f"{REQUESTS}/{made['id']}").json()["can_change_collection"] is True
    assert (
        signed_in(app, Role.EDITOR).get(f"{REQUESTS}/{made['id']}").json()["can_change_collection"]
        is True
    )
    assert viewer.get(f"{REQUESTS}/{made['id']}").status_code in (403, 404)


def test_a_machine_token_may_not_place_a_request(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    made = submitted(sam)
    token = client.post(
        "/api/v1/tokens", json={"name": "Script", "role": "admin"}, headers=admin()
    ).json()["token"]

    refused = client.put(
        f"{REQUESTS}/{made['id']}/collection", json={"collection_id": None}, headers=bearer(token)
    )

    assert refused.status_code == 403
    assert (
        client.get(f"{REQUESTS}/{made['id']}", headers=bearer(token)).json()[
            "can_change_collection"
        ]
        is False
    )


# --- What each person sees -----------------------------------------------------------------


def test_a_requester_sees_only_the_name_of_someone_elses_collection(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    made = submitted(sam)
    editor = signed_in(app, Role.EDITOR)
    holders = created(editor, "Sensor holders")
    place(editor, made["id"], holders["id"])

    assert sam.get(f"{REQUESTS}/{made['id']}").json()["collection"] == {
        "id": holders["id"],
        "name": "Sensor holders",
        "can_open": False,
    }
    assert sam.get(f"{COLLECTIONS}/{holders['id']}").status_code == 404
    assert editor.get(f"{REQUESTS}/{made['id']}").json()["collection"]["can_open"] is True


def test_the_collection_page_lists_its_requests_with_their_status(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    holders = created(sam, "Sensor holders")
    mine = submitted(sam, title="Holder v1", collection_id=holders["id"])
    put_in(sam, mine["id"], "queued")
    brother = person(app, "ben")
    his = submitted(brother, title="Holder v2")
    place(signed_in(app, Role.ADMIN), his["id"], holders["id"])

    listed = sam.get(f"{COLLECTIONS}/{holders['id']}").json()["requests"]

    assert [(r["title"], r["status"], r["requester"], r["can_open"]) for r in listed] == [
        ("Holder v2", "submitted", "ben", False),
        ("Holder v1", "queued", "sam", True),
    ]


# --- Deleting a collection --------------------------------------------------------------


def test_deleting_a_collection_keeps_its_requests_and_takes_them_out(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    holders = created(sam, "Sensor holders")
    made = submitted(sam, collection_id=holders["id"])

    assert sam.delete(f"{COLLECTIONS}/{holders['id']}", headers=CSRF).status_code == 204

    read = sam.get(f"{REQUESTS}/{made['id']}").json()
    assert read["collection"] is None
    last = _history(sam, made["id"])[-1]
    assert (last["kind"], last["from_collection"], last["username"]) == (
        "collection_removed",
        "Sensor holders",
        "sam",
    )


# --- Last activity and the picker ---------------------------------------------------------


def _created_days_ago(db: Session, collection_id: int, days: int) -> None:
    found = db.get(Collection, collection_id)
    assert found is not None
    found.created_at = datetime.now(UTC) - timedelta(days=days)
    db.commit()


def test_putting_or_moving_a_request_in_is_activity_but_its_status_changes_are_not(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    second = created(sam, "Second")
    _created_days_ago(db, first["id"], 2)
    _created_days_ago(db, second["id"], 1)
    assert names(sam) == ["Second", "First"]

    made = submitted(sam, collection_id=first["id"])
    assert names(sam) == ["First", "Second"]

    other = submitted(sam, collection_id=second["id"])
    assert names(sam) == ["Second", "First"]
    move(signed_in(app, Role.ADMIN), made["id"], "submitted", "rejected", "Not now")
    assert names(sam) == ["Second", "First"]

    edit(sam, other["id"], collection_id=first["id"])
    assert names(sam) == ["First", "Second"]


def test_the_picker_offers_the_collections_a_request_may_go_in_by_last_activity(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    sam = person(app, "sam")
    old = created(sam, "Old")
    created(sam, "New")
    _created_days_ago(db, old["id"], 1)
    created(person(app, "maya"), "Maya's")

    assert [c["name"] for c in sam.get(f"{COLLECTIONS}/choices").json()] == ["New", "Old"]

    submitted(sam, collection_id=old["id"])
    assert [c["name"] for c in sam.get(f"{COLLECTIONS}/choices").json()] == ["Old", "New"]
    every = signed_in(app, Role.EDITOR).get(f"{COLLECTIONS}/choices").json()
    assert {c["name"] for c in every} == {"Old", "New", "Maya's"}
    assert {c["owner"]["username"] for c in every} == {"sam", "maya"}


def test_the_end_of_a_print_job_of_a_request_in_it_is_activity(
    app: FastAPI, client: TestClient, db: Session, token: str
) -> None:
    sam = person(app, "sam")
    holders = created(sam, "Sensor holders")
    made = submitted(sam, collection_id=holders["id"])
    put_in(sam, made["id"], "queued")
    printed = job(db, received(client, token), at("2099-01-01"), ams_g=5)

    linked = link(signed_in(app, Role.ADMIN), made["id"], printed)

    assert linked.status_code == 200, linked.text
    activity = sam.get(f"{COLLECTIONS}/{holders['id']}").json()["last_activity"]
    assert datetime.fromisoformat(activity) == at("2099-01-01")
