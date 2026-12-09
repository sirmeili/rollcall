"""Labels on collections (#421): the owner, Editors and Admins put labels on a collection and
take them off, picking from type-ahead that offers only labels on collections the caller can
see. Labels are matched without regard to case and shown as first typed."""

from typing import Any

from api_helpers import CSRF, signed_in
from collection_helpers import COLLECTIONS, created, names, problems
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from request_helpers import person

from rollcall.domain.enums import Role

LABELS = f"{COLLECTIONS}/labels"


def label(user: TestClient, collection_id: int, labels: list[str]) -> Response:
    return user.put(f"{COLLECTIONS}/{collection_id}/labels", json={"labels": labels}, headers=CSRF)


def labelled(user: TestClient, collection_id: int, labels: list[str]) -> dict[str, Any]:
    response = label(user, collection_id, labels)
    assert response.status_code == 200, response.text
    return response.json()


def offered(user: TestClient, prefix: str = "") -> list[str]:
    response = user.get(LABELS, params={"prefix": prefix})
    assert response.status_code == 200, response.text
    return response.json()


def listed_labels(user: TestClient) -> dict[str, list[str]]:
    """Each collection's labels on the user's Collections page, by its name."""
    return {c["name"]: c["labels"] for c in user.get(COLLECTIONS).json()}


# --- Putting labels on and taking them off ----------------------------------------------


def test_the_owner_puts_labels_on_and_takes_them_off(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    made = created(sam, "Sensor holders")

    assert made["labels"] == []
    assert labelled(sam, made["id"], ["Winnie", "Gifts"])["labels"] == ["Gifts", "Winnie"]
    assert sam.get(f"{COLLECTIONS}/{made['id']}").json()["labels"] == ["Gifts", "Winnie"]
    assert listed_labels(sam) == {"Sensor holders": ["Gifts", "Winnie"]}

    assert labelled(sam, made["id"], ["Winnie"])["labels"] == ["Winnie"]
    assert labelled(sam, made["id"], [])["labels"] == []


def test_editors_and_admins_label_anyones_collection(app: FastAPI, client: TestClient) -> None:
    made = created(person(app, "maya"), "Maya's")

    for role in (Role.EDITOR, Role.ADMIN):
        staff = signed_in(app, role)

        assert labelled(staff, made["id"], [role.value])["labels"] == [role.value]


def test_a_requester_gets_404_labelling_another_users_collection(
    app: FastAPI, client: TestClient
) -> None:
    maya = person(app, "maya")
    theirs = created(maya, "Maya's")
    sam = person(app, "sam")

    assert label(sam, theirs["id"], ["Mine"]).status_code == 404
    assert label(sam, 999, ["Mine"]).status_code == 404
    assert maya.get(f"{COLLECTIONS}/{theirs['id']}").json()["labels"] == []


def test_a_viewer_without_requester_may_not_label_or_look_up_labels(
    app: FastAPI, client: TestClient
) -> None:
    made = created(person(app, "maya"))
    vic = person(app, "vic", requester=False)

    assert label(vic, made["id"], ["Winnie"]).status_code == 403
    assert vic.get(LABELS).status_code == 403


# --- The rules --------------------------------------------------------------------------


def test_a_label_is_trimmed_1_to_40_characters_with_no_commas(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    made = created(sam)

    assert labelled(sam, made["id"], ["  Winnie  "])["labels"] == ["Winnie"]
    assert labelled(sam, made["id"], ["x" * 40])["labels"] == ["x" * 40]
    assert problems(label(sam, made["id"], ["   "])) == {"labels": "A label can't be blank."}
    assert problems(label(sam, made["id"], ["x" * 41])) == {
        "labels": "Keep each label to 40 characters."
    }
    assert problems(label(sam, made["id"], ["Winnie, Gifts"])) == {
        "labels": "A label can't have a comma in it."
    }
    # A refused change leaves the labels as they were.
    assert sam.get(f"{COLLECTIONS}/{made['id']}").json()["labels"] == ["x" * 40]


def test_a_collection_has_at_most_20_labels(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    made = created(sam)
    twenty = [f"Label {n:02}" for n in range(20)]

    assert labelled(sam, made["id"], twenty)["labels"] == twenty
    assert problems(label(sam, made["id"], [*twenty, "One more"])) == {
        "labels": "Keep to 20 labels."
    }


def test_a_collection_has_each_label_once_without_regard_to_case(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    made = created(sam)

    assert labelled(sam, made["id"], ["Winnie", "winnie", "WINNIE"])["labels"] == ["Winnie"]
    # The same label in another case is still the one first typed.
    assert labelled(sam, made["id"], ["winnie", "Gifts"])["labels"] == ["Gifts", "Winnie"]
    # 21 labels that are 20 without regard to case are within the limit.
    twenty = [f"Label {n:02}" for n in range(20)]
    assert len(labelled(sam, made["id"], [*twenty, "LABEL 00"])["labels"]) == 20


def test_a_label_is_shown_as_first_typed_on_the_callers_other_collections(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    second = created(sam, "Second")
    labelled(sam, first["id"], ["Winnie"])

    assert labelled(sam, second["id"], ["winnie"])["labels"] == ["Winnie"]


def test_another_users_spelling_isnt_revealed_to_a_requester(
    app: FastAPI, client: TestClient
) -> None:
    maya = person(app, "maya")
    labelled(maya, created(maya, "Maya's")["id"], ["Winnie"])
    sam = person(app, "sam")

    assert labelled(sam, created(sam, "Sam's")["id"], ["winnie"])["labels"] == ["winnie"]


def test_labelling_is_not_activity(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    created(sam, "Second")

    labelled_first = labelled(sam, first["id"], ["Winnie"])

    assert labelled_first["last_activity"] == labelled_first["created_at"]
    assert names(sam) == ["Second", "First"]


# --- Type-ahead -------------------------------------------------------------------------


def test_type_ahead_offers_labels_matched_by_prefix_without_regard_to_case(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    labelled(sam, created(sam, "First")["id"], ["Winnie", "Gifts", "Wine rack"])
    labelled(sam, created(sam, "Second")["id"], ["winnie", "Garden"])

    assert offered(sam, "wi") == ["Wine rack", "Winnie"]
    assert offered(sam, "G") == ["Garden", "Gifts"]
    assert offered(sam, "nnie") == []
    assert offered(sam) == ["Garden", "Gifts", "Wine rack", "Winnie"]


def test_type_ahead_offers_only_labels_on_collections_the_caller_can_see(
    app: FastAPI, client: TestClient
) -> None:
    maya = person(app, "maya")
    labelled(maya, created(maya, "Maya's")["id"], ["Winnie", "Secret"])
    sam = person(app, "sam")
    labelled(sam, created(sam, "Sam's")["id"], ["Winnie"])
    dana = signed_in(app, Role.EDITOR)

    assert offered(sam) == ["Winnie"]
    assert offered(dana) == ["Secret", "Winnie"]


def test_type_ahead_treats_like_wildcards_as_plain_characters(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    labelled(sam, created(sam)["id"], ["100% done", "1000 parts", "a_b"])

    assert offered(sam, "100%") == ["100% done"]
    assert offered(sam, "a_") == ["a_b"]
    assert offered(sam, "%") == []


# --- A label exists only while a collection has it --------------------------------------


def test_a_label_taken_off_its_last_collection_is_no_longer_offered(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    second = created(sam, "Second")
    labelled(sam, first["id"], ["Winnie", "Gifts"])
    labelled(sam, second["id"], ["Winnie"])

    labelled(sam, first["id"], [])
    assert offered(sam) == ["Winnie"]

    assert sam.delete(f"{COLLECTIONS}/{second['id']}", headers=CSRF).status_code == 204
    assert offered(sam) == []
