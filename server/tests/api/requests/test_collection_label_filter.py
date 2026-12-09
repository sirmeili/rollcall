"""The Collections page's filters and totals (#422): collections filtered by labels, all of
them (AND) without regard to case, and by owner for Editors and Admins (me, everyone or one
user), with the totals of the matching collections the caller can see, broken down by owner
for everyone. A Requester's are only ever their own."""

from typing import Any

import pytest
from api_helpers import signed_in
from collection_helpers import COLLECTIONS, created, user_id
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import person, stock
from sqlalchemy import delete
from sqlalchemy.orm import Session
from test_collection_labels import labelled
from test_collection_totals import part, put_job_in
from test_request_cost import BLACK_PLA, default_price, printed, spool_of, used

from rollcall.db.models import User, UserSession
from rollcall.domain.enums import Role

TOTALS = f"{COLLECTIONS}/totals"


@pytest.fixture
def frank(app: FastAPI, client: TestClient) -> TestClient:
    return person(app, "frank", Role.ADMIN, requester=False)


def listed(user: TestClient, **params: Any) -> list[str]:
    response = user.get(COLLECTIONS, params=params)
    assert response.status_code == 200, response.text
    return sorted(c["name"] for c in response.json())


def totals(user: TestClient, **params: Any) -> dict[str, Any]:
    response = user.get(TOTALS, params=params)
    assert response.status_code == 200, response.text
    return response.json()


def collection(user: TestClient, name: str, *labels: str) -> int:
    made = created(user, name)["id"]
    labelled(user, made, list(labels))
    return made


# --- Labels -------------------------------------------------------------------------------


def test_several_labels_match_the_collections_with_all_of_them(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    collection(sam, "Scarf", "Winnie", "Gifts")
    collection(sam, "Desk tidy", "Winnie")
    collection(sam, "Vase", "Gifts")
    collection(sam, "Sensor holders")

    assert listed(sam, label="Winnie") == ["Desk tidy", "Scarf"]
    assert listed(sam, label=["Winnie", "Gifts"]) == ["Scarf"]
    assert listed(sam) == ["Desk tidy", "Scarf", "Sensor holders", "Vase"]


def test_labels_match_without_regard_to_case_or_surrounding_spaces(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    collection(sam, "Scarf", "Winnie")

    assert listed(sam, label=" winnie ") == ["Scarf"]
    assert listed(sam, label="Win") == []
    assert listed(sam, label="%") == []


def test_a_requester_only_ever_gets_their_own_collections(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    maya = person(app, "maya")
    collection(sam, "Sam's scarf", "Winnie")
    collection(maya, "Maya's scarf", "Winnie")

    assert listed(sam, label="Winnie") == ["Sam's scarf"]
    assert listed(sam, label="Winnie", owner="everyone") == ["Sam's scarf"]
    assert listed(sam, owner=str(user_id(app, "maya"))) == []


# --- Owner ----------------------------------------------------------------------------------


def test_editors_and_admins_filter_by_owner_me_everyone_or_one_user(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    collection(sam, "Sam's scarf", "Winnie")
    for role in (Role.EDITOR, Role.ADMIN):
        staff = signed_in(app, role)
        collection(staff, f"{role.value}'s scarf", "Winnie")

        assert listed(staff, owner="me") == [f"{role.value}'s scarf"]
        assert listed(staff, owner=str(user_id(app, "sam"))) == ["Sam's scarf"]
        # Every collection they can see unless an owner is asked for, as the Requests
        # page's collection filter wants.
        assert "Sam's scarf" in listed(staff, owner="everyone")
        assert listed(staff, owner="everyone") == listed(staff)


def test_an_owner_filter_that_is_not_me_everyone_or_a_user_id_is_refused(
    app: FastAPI, frank: TestClient
) -> None:
    for owner in ("someone", "-1", ""):
        assert frank.get(COLLECTIONS, params={"owner": owner}).status_code == 422
        assert frank.get(TOTALS, params={"owner": owner}).status_code == 422


def test_too_many_or_too_long_labels_are_refused(frank: TestClient) -> None:
    assert frank.get(COLLECTIONS, params={"label": ["x"] * 21}).status_code == 422
    assert frank.get(TOTALS, params={"label": "x" * 201}).status_code == 422


# --- Totals ---------------------------------------------------------------------------------


def _priced_spool(app: FastAPI, frank: TestClient, pla: int) -> int:
    # $20.00 for 1000 g: 2 cents a gram.
    default_price(frank, pla, 2000)
    return spool_of(app, pla)


def _test_print(
    app: FastAPI, frank: TestClient, spool: int, collection_id: int, grams: int
) -> None:
    job = printed(app, [spool])
    used(frank, job, spool, grams)
    put_job_in(frank, collection_id, job)


@pytest.fixture
def pla(client: TestClient, token: str) -> int:
    """A product with one Received 1 kg spool."""
    return stock(client, token, BLACK_PLA, "PLA", "received")


def test_totals_add_up_the_matching_collections(
    app: FastAPI, client: TestClient, frank: TestClient, pla: int
) -> None:
    spool = _priced_spool(app, frank, pla)
    scarf = collection(frank, "Scarf", "Winnie", "Gifts")
    desk = collection(frank, "Desk tidy", "Winnie")
    vase = collection(frank, "Vase", "Gifts")
    _test_print(app, frank, spool, scarf, 10)
    _test_print(app, frank, spool, desk, 20)
    _test_print(app, frank, spool, vase, 40)

    assert totals(frank, label="Winnie", owner="me")["totals"] == {
        "direct": part(30, 60),
        "requests": part(0, 0, provisional=False),
        "total": part(30, 60),
    }
    assert totals(frank, label=["winnie", "GIFTS"], owner="me")["totals"]["total"] == part(10, 20)
    assert totals(frank, label="Nobody")["totals"]["total"] == part(0, 0, provisional=False)


def test_everyone_breaks_the_totals_down_by_owner(
    app: FastAPI, client: TestClient, db: Session, frank: TestClient, pla: int
) -> None:
    spool = _priced_spool(app, frank, pla)
    sam = person(app, "sam")
    zoe = person(app, "zoe")
    _test_print(app, frank, spool, collection(sam, "Sam's scarf", "Winnie"), 10)
    _test_print(app, frank, spool, collection(sam, "Sam's hat", "Winnie"), 5)
    _test_print(app, frank, spool, collection(zoe, "Zoe's scarf", "Winnie"), 20)
    _test_print(app, frank, spool, collection(frank, "Frank's scarf", "Winnie"), 40)
    _test_print(app, frank, spool, collection(frank, "Frank's vase", "Gifts"), 80)
    leaving = person(app, "leaving")
    _test_print(app, frank, spool, collection(leaving, "Ownerless", "Winnie"), 1)
    # Accounts aren't deleted through the app yet; the database's own rule keeps the
    # collection, with no owner.
    leaving_id = user_id(app, "leaving")
    db.execute(delete(UserSession).where(UserSession.user_id == leaving_id))
    db.execute(delete(User).where(User.id == leaving_id))
    db.commit()

    found = totals(frank, label="Winnie", owner="everyone")

    assert found["totals"]["total"] == part(76, 152)
    # By username, without regard to case; collections with no owner last.
    assert [
        (o["owner"] and o["owner"]["username"], o["totals"]["total"]) for o in found["owners"]
    ] == [
        ("frank", part(40, 80)),
        ("sam", part(15, 30)),
        ("zoe", part(20, 40)),
        (None, part(1, 2)),
    ]


def test_the_breakdown_by_owner_is_only_for_everyone(
    app: FastAPI, client: TestClient, frank: TestClient
) -> None:
    sam = person(app, "sam")
    collection(sam, "Sam's scarf", "Winnie")

    assert totals(frank, label="Winnie", owner="me")["owners"] == []
    assert totals(frank, owner=str(user_id(app, "sam")))["owners"] == []
    assert totals(sam, label="Winnie")["owners"] == []


def test_a_requesters_totals_are_only_ever_their_own(
    app: FastAPI, client: TestClient, frank: TestClient, pla: int
) -> None:
    spool = _priced_spool(app, frank, pla)
    sam = person(app, "sam")
    maya = person(app, "maya")
    _test_print(app, frank, spool, collection(sam, "Sam's scarf", "Winnie"), 10)
    _test_print(app, frank, spool, collection(maya, "Maya's scarf", "Winnie"), 20)

    assert totals(sam, label="Winnie", owner="everyone")["totals"]["total"] == part(10, 20)
    assert totals(sam, owner=str(user_id(app, "maya")))["totals"]["total"] == part(
        0, 0, provisional=False
    )
