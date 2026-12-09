"""The Requests list's collection filter (#418): only the chosen collection's requests, on
both tabs, from the collections the caller can see."""

from api_helpers import CSRF, admin, bearer, signed_in
from collection_helpers import created, problems
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import REQUESTS, person, put_in, submitted

from rollcall.domain.enums import Role

NOT_YOURS = {"collection": "Choose one of your collections."}


def _ids(user: TestClient, query: str) -> list[int]:
    response = user.get(f"{REQUESTS}{query}")
    assert response.status_code == 200, response.text
    return [r["id"] for r in response.json()]


def test_editors_and_admins_keep_only_one_collections_requests_on_both_tabs(
    app: FastAPI, client: TestClient
) -> None:
    sam, maya = person(app, "sam"), person(app, "maya")
    holders = created(sam, "Sensor holders")["id"]
    gifts = created(maya, "Gifts")["id"]
    held = submitted(sam, collection_id=holders)["id"]
    held_closed = submitted(sam, collection_id=holders)["id"]
    put_in(sam, held_closed, "picked_up")
    submitted(maya, collection_id=gifts)
    submitted(sam)

    for role in (Role.EDITOR, Role.ADMIN):
        user = signed_in(app, role)
        assert _ids(user, f"?collection={holders}") == [held]
        assert _ids(user, f"?tab=closed&collection={holders}") == [held_closed]


def test_the_collection_filter_goes_with_the_other_filters(
    app: FastAPI, client: TestClient
) -> None:
    dana = person(app, "dana", Role.EDITOR)
    sam = person(app, "sam")
    holders = created(dana, "Sensor holders")["id"]
    hers = submitted(dana, collection_id=holders)["id"]
    queued = submitted(dana, collection_id=holders)["id"]
    put_in(dana, queued, "queued")
    theirs = submitted(sam)["id"]
    placed = dana.put(
        f"{REQUESTS}/{theirs}/collection", json={"collection_id": holders}, headers=CSRF
    )
    assert placed.status_code == 200, placed.text

    assert _ids(dana, f"?collection={holders}&status=queued") == [queued]
    assert _ids(dana, f"?collection={holders}&status=submitted") == [hers, theirs]
    assert _ids(dana, f"?collection={holders}&mine=true") == [hers, queued]


def test_a_requester_keeps_only_their_own_collections_requests(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    holders = created(sam, "Sensor holders")["id"]
    held = submitted(sam, collection_id=holders)["id"]
    submitted(sam)

    assert _ids(sam, f"?collection={holders}") == [held]
    assert _ids(sam, f"?tab=closed&collection={holders}") == []


def test_a_requester_may_not_filter_by_someone_elses_collection(
    app: FastAPI, client: TestClient
) -> None:
    sam, maya = person(app, "sam"), person(app, "maya")
    gifts = created(maya, "Gifts")["id"]

    response = sam.get(f"{REQUESTS}?collection={gifts}")

    assert response.status_code == 422
    assert problems(response) == NOT_YOURS


def test_an_unknown_collection_is_refused_as_not_one_of_yours(
    app: FastAPI, client: TestClient
) -> None:
    response = signed_in(app, Role.EDITOR).get(f"{REQUESTS}?collection=999")

    assert response.status_code == 422
    assert problems(response) == NOT_YOURS


def test_a_machine_token_may_not_filter_by_collection(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    holders = created(sam, "Sensor holders")["id"]
    token = client.post(
        "/api/v1/tokens", json={"name": "Script", "role": "admin"}, headers=admin()
    ).json()["token"]

    listed = client.get(f"{REQUESTS}?collection={holders}", headers=bearer(token))

    assert listed.status_code == 422
    assert problems(listed) == NOT_YOURS
