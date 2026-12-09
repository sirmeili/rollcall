"""Requests in collections (#417): putting a request in a collection from the request form,
request edit or its own route, moving it and taking it out, who may, its request history,
the Collection page's requests, request detail's collection, and last activity."""

from typing import Any

from api_helpers import CSRF
from collection_helpers import COLLECTIONS, created
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, person, submitted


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
