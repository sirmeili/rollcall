"""Creating, editing and seeing collections (#416): a Requester's own, or every collection
for Editors and Admins, ordered by last activity."""

from datetime import UTC, datetime, timedelta

from api_helpers import CSRF, signed_in
from collection_helpers import (
    COLLECTIONS,
    change_owner,
    create,
    created,
    edit,
    names,
    problems,
    user_id,
)
from fastapi import FastAPI
from fastapi.testclient import TestClient
from request_helpers import person
from sqlalchemy import delete
from sqlalchemy.orm import Session

from rollcall.db.models import User, UserSession
from rollcall.db.request_models import Collection
from rollcall.domain.enums import Role

# --- Creating ---------------------------------------------------------------------------


def test_a_requester_creates_a_collection_and_reads_it_back(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")

    made = created(sam, "Sensor holders", "v2 has a wider clip")
    read = sam.get(f"{COLLECTIONS}/{made['id']}")

    assert read.status_code == 200
    body = read.json()
    assert body["name"] == "Sensor holders"
    assert body["description"] == "v2 has a wider clip"
    assert body["owner"]["username"] == "sam"
    assert body["can_edit"] is True
    assert body["can_change_owner"] is False


def test_editors_and_admins_create_collections_too(app: FastAPI, client: TestClient) -> None:
    for role in (Role.EDITOR, Role.ADMIN):
        staff = signed_in(app, role)

        assert created(staff, "Gifts")["owner"]["username"] == f"{role.value}-user"


def test_a_viewer_without_requester_may_not_create_or_list_collections(
    app: FastAPI, client: TestClient
) -> None:
    vic = person(app, "vic", requester=False)

    assert create(vic).status_code == 403
    assert vic.get(COLLECTIONS).status_code == 403


def test_a_name_is_required_trimmed_and_up_to_100_characters(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")

    assert problems(create(sam, "   ")) == {"name": "Give the collection a name."}
    assert create(sam, "x" * 101).status_code == 422
    assert created(sam, "  Sensor holders  ")["name"] == "Sensor holders"
    assert created(sam, "y" * 100)["name"] == "y" * 100


def test_a_description_is_optional_and_up_to_2000_characters(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")

    assert created(sam, "Plain")["description"] == ""
    assert created(sam, "Long", "d" * 2000)["description"] == "d" * 2000
    assert create(sam, "Too long", "d" * 2001).status_code == 422


def test_a_name_is_unique_per_owner_without_regard_to_case(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    maya = person(app, "maya")
    created(sam, "Sensor holders")

    assert problems(create(sam, "sensor HOLDERS")) == {
        "name": "You already have a collection called sensor HOLDERS."
    }
    assert created(maya, "Sensor holders")["owner"]["username"] == "maya"


# --- Seeing -----------------------------------------------------------------------------


def test_a_requester_lists_only_their_own_collections(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    maya = person(app, "maya")
    created(sam, "Sam's")
    created(maya, "Maya's")

    assert names(sam) == ["Sam's"]
    assert names(maya) == ["Maya's"]


def test_editors_and_admins_list_every_collection_with_its_owner(
    app: FastAPI, client: TestClient
) -> None:
    created(person(app, "sam"), "Sam's")
    created(person(app, "maya"), "Maya's")

    for role in (Role.EDITOR, Role.ADMIN):
        listed = signed_in(app, role).get(COLLECTIONS).json()

        assert {(c["name"], c["owner"]["username"]) for c in listed} == {
            ("Sam's", "sam"),
            ("Maya's", "maya"),
        }


def _created_days_ago(db: Session, collection_id: int, days: int) -> None:
    found = db.get(Collection, collection_id)
    assert found is not None
    found.created_at = datetime.now(UTC) - timedelta(days=days)
    db.commit()


def test_collections_are_ordered_by_last_activity_created_or_renamed_newest_first(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    second = created(sam, "Second")
    third = created(sam, "Third")
    for made, days in ((first, 3), (second, 2), (third, 1)):
        _created_days_ago(db, made["id"], days)

    assert names(sam) == ["Third", "Second", "First"]

    renamed = edit(sam, first["id"], "First again").json()

    assert renamed["last_activity"] > renamed["created_at"]
    assert names(sam) == ["First again", "Third", "Second"]


def test_editing_only_the_description_is_not_activity(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    sam = person(app, "sam")
    first = created(sam, "First")
    created(sam, "Second")
    _created_days_ago(db, first["id"], 1)

    edited = edit(sam, first["id"], "First", "A new description").json()

    assert edited["last_activity"] == edited["created_at"]
    assert names(sam) == ["Second", "First"]


def test_a_requester_gets_404_for_another_users_collection(
    app: FastAPI, client: TestClient
) -> None:
    theirs = created(person(app, "maya"))["id"]
    sam = person(app, "sam")

    assert sam.get(f"{COLLECTIONS}/{theirs}").status_code == 404
    assert edit(sam, theirs, "Mine now").status_code == 404
    assert sam.delete(f"{COLLECTIONS}/{theirs}", headers=CSRF).status_code == 404
    assert sam.get(f"{COLLECTIONS}/999").status_code == 404


# --- Editing and deleting ---------------------------------------------------------------


def test_the_owner_renames_and_edits_the_description(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    made = created(sam, "Sensor holders", "v1")

    response = edit(sam, made["id"], "Sensor holders v2", "Wider clip")

    assert response.status_code == 200
    assert (response.json()["name"], response.json()["description"]) == (
        "Sensor holders v2",
        "Wider clip",
    )
    assert sam.get(f"{COLLECTIONS}/{made['id']}").json()["name"] == "Sensor holders v2"


def test_renaming_follows_the_name_rules(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    made = created(sam, "Sensor holders")
    created(sam, "Gifts")

    assert problems(edit(sam, made["id"], "GIFTS")) == {
        "name": "You already have a collection called GIFTS."
    }
    assert problems(edit(sam, made["id"], "")) == {"name": "Give the collection a name."}
    # A change of case alone keeps the collection's own name.
    assert edit(sam, made["id"], "SENSOR holders").status_code == 200


def test_editors_and_admins_rename_anyones_collection(app: FastAPI, client: TestClient) -> None:
    made = created(person(app, "maya"), "Maya's")

    for role in (Role.EDITOR, Role.ADMIN):
        staff = signed_in(app, role)
        read = staff.get(f"{COLLECTIONS}/{made['id']}").json()

        assert (read["can_edit"], read["can_change_owner"]) == (True, True)
        assert edit(staff, made["id"], f"Tidied by {role.value}").status_code == 200


def test_a_name_taken_by_the_owner_names_the_owner_to_an_editor(
    app: FastAPI, client: TestClient
) -> None:
    maya = person(app, "maya")
    made = created(maya, "Maya's")
    created(maya, "Gifts")
    dana = signed_in(app, Role.EDITOR)

    assert problems(edit(dana, made["id"], "gifts")) == {
        "name": "maya already has a collection called gifts."
    }


def test_the_owner_editors_and_admins_delete_a_collection(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    mine = created(sam, "Mine")
    others = [created(sam, f"For staff {n}") for n in range(2)]

    assert sam.delete(f"{COLLECTIONS}/{mine['id']}", headers=CSRF).status_code == 204
    for role, made in zip((Role.EDITOR, Role.ADMIN), others, strict=True):
        staff = signed_in(app, role)
        assert staff.delete(f"{COLLECTIONS}/{made['id']}", headers=CSRF).status_code == 204

    assert names(sam) == []
    assert sam.get(f"{COLLECTIONS}/{mine['id']}").status_code == 404


# --- Owners -----------------------------------------------------------------------------


def test_editors_and_admins_hand_a_collection_to_another_owner(
    app: FastAPI, client: TestClient
) -> None:
    sam = person(app, "sam")
    maya = person(app, "maya")
    made = created(sam, "Sensor holders")

    for role in (Role.EDITOR, Role.ADMIN):
        staff = signed_in(app, role)
        response = change_owner(staff, made["id"], user_id(app, "maya"))
        assert response.status_code == 200
        assert response.json()["owner"]["username"] == "maya"

    assert names(maya) == ["Sensor holders"]
    assert names(sam) == []
    assert sam.get(f"{COLLECTIONS}/{made['id']}").status_code == 404


def test_the_owner_may_not_hand_their_collection_over(app: FastAPI, client: TestClient) -> None:
    sam = person(app, "sam")
    person(app, "maya")
    made = created(sam)

    assert change_owner(sam, made["id"], user_id(app, "maya")).status_code == 403
    assert sam.get(f"{COLLECTIONS}/{made['id']}").json()["owner"]["username"] == "sam"


def test_a_new_owner_is_an_account_that_isnt_disabled_and_has_no_collection_of_that_name(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    sam = person(app, "sam")
    maya = person(app, "maya")
    made = created(sam, "Gifts")
    created(maya, "GIFTS")
    person(app, "gone")
    gone = db.get(User, user_id(app, "gone"))
    assert gone is not None
    gone.disabled_at = datetime.now(UTC)
    db.commit()
    dana = signed_in(app, Role.EDITOR)

    not_disabled = {"owner_id": "Choose an account that isn't disabled."}
    assert problems(change_owner(dana, made["id"], 999)) == not_disabled
    assert problems(change_owner(dana, made["id"], gone.id)) == not_disabled
    assert problems(change_owner(dana, made["id"], user_id(app, "maya"))) == {
        "owner_id": "maya already has a collection called Gifts."
    }


def test_deleting_the_owners_account_keeps_the_collection_with_no_owner(
    app: FastAPI, client: TestClient, db: Session
) -> None:
    sam = person(app, "sam")
    made = created(sam, "Sensor holders")
    sam_id = user_id(app, "sam")
    # Accounts aren't deleted through the app yet; the database's own rule keeps the
    # collection.
    db.execute(delete(UserSession).where(UserSession.user_id == sam_id))
    db.execute(delete(User).where(User.id == sam_id))
    db.commit()
    dana = signed_in(app, Role.EDITOR)

    read = dana.get(f"{COLLECTIONS}/{made['id']}")
    listed = dana.get(COLLECTIONS).json()

    assert read.status_code == 200
    assert read.json()["owner"] is None
    assert [(c["name"], c["owner"]) for c in listed] == [("Sensor holders", None)]
    # With no owner, it can still be renamed, and handed to someone.
    assert edit(dana, made["id"], "Sensor holders, old").status_code == 200
    person(app, "maya")
    handed = change_owner(dana, made["id"], user_id(app, "maya"))
    assert handed.json()["owner"]["username"] == "maya"
