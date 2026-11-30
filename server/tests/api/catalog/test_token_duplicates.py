"""A possible duplicate a machine token decides records the token, and the shopping list
history of a Same product names it (#341)."""

import pytest
from api_helpers import admin, bearer, scan
from fastapi.testclient import TestClient
from ofdb_fake import refresh
from sqlalchemy.orm import Session
from test_machine_tokens import make_token
from test_possible_duplicates import HAND, NEAR_BLACK, REVIEW, _duplicates, _item

from rollcall.db.shopping_models import PossibleDuplicate
from rollcall.domain.enums import Role


@pytest.fixture
def ha(client: TestClient) -> dict:
    refresh(client)
    return make_token(client, Role.EDITOR, name="Kitchen HA")


def _possible_duplicate(client: TestClient, token: str) -> tuple[dict, int]:
    """A scanned near black, possibly the "From the catalog" Black; and that Black's id."""
    body = client.post(
        HAND, json={"catalog_color": "var-black", "spools": 1}, headers=admin()
    ).json()
    [black] = [i["product"]["id"] for line in body["lines"] for i in line["items"]]
    scan(client, token, NEAR_BLACK, "received")
    [duplicate] = _duplicates(client)
    return duplicate, black


def test_same_product_with_a_token_is_by_the_token(
    client: TestClient, db: Session, token: str, ha: dict
) -> None:
    duplicate, black = _possible_duplicate(client, token)

    response = client.post(
        f"{REVIEW}/duplicates/{duplicate['id']}/same-product",
        json={"candidate_id": black},
        headers=bearer(ha["token"]),
    )

    assert response.status_code == 204, response.text
    newest = _item(client, duplicate["product"]["id"])["shopping_history"][0]
    assert (newest["action"], newest["by"]) == ("same_product", "Kitchen HA")
    decided = db.get_one(PossibleDuplicate, duplicate["id"])
    assert (decided.decided_by, decided.decided_by_token_id) == (None, ha["id"])


def test_keep_separate_with_a_token_records_the_token(
    client: TestClient, db: Session, token: str, ha: dict
) -> None:
    duplicate, _ = _possible_duplicate(client, token)

    response = client.post(
        f"{REVIEW}/duplicates/{duplicate['id']}/keep-separate", headers=bearer(ha["token"])
    )

    assert response.status_code == 204, response.text
    decided = db.get_one(PossibleDuplicate, duplicate["id"])
    assert decided.decided_by_token_id == ha["id"]

    client.post(f"{REVIEW}/duplicates/{duplicate['id']}/restore", headers=admin())

    db.refresh(decided)
    assert decided.decided_by_token_id is None
