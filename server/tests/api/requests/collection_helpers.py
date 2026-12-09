"""Helpers for collection tests: creating, editing and listing collections."""

from typing import Any

from api_helpers import CSRF
from fastapi import FastAPI
from fastapi.testclient import TestClient
from httpx import Response
from sqlalchemy import select

from rollcall.db.models import User

COLLECTIONS = "/api/v1/collections"


def create(user: TestClient, name: str = "Sensor holders", description: str = "") -> Response:
    return user.post(COLLECTIONS, json={"name": name, "description": description}, headers=CSRF)


def created(
    user: TestClient, name: str = "Sensor holders", description: str = ""
) -> dict[str, Any]:
    response = create(user, name, description)
    assert response.status_code == 201, response.text
    return response.json()


def edit(user: TestClient, collection_id: int, name: str, description: str = "") -> Response:
    return user.patch(
        f"{COLLECTIONS}/{collection_id}",
        json={"name": name, "description": description},
        headers=CSRF,
    )


def change_owner(user: TestClient, collection_id: int, owner_id: int) -> Response:
    return user.put(
        f"{COLLECTIONS}/{collection_id}/owner", json={"owner_id": owner_id}, headers=CSRF
    )


def names(user: TestClient) -> list[str]:
    """The collections the user's Collections page lists, in its order."""
    response = user.get(COLLECTIONS)
    assert response.status_code == 200, response.text
    return [c["name"] for c in response.json()]


def problems(response: Response) -> dict[str, str]:
    """An INVALID refusal's problems, by field."""
    assert response.status_code == 422, response.text
    return response.json()["detail"]["problems"]


def user_id(app: FastAPI, username: str) -> int:
    with app.state.session_factory() as session:
        found = session.scalar(select(User).where(User.username == username))
        assert found is not None
        return found.id
