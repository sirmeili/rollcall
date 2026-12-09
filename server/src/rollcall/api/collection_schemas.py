"""Request and response bodies for collections, and Print Requests' collection dataclasses
mapped onto them."""

from datetime import datetime
from typing import Annotated

from pydantic import BaseModel, Field, StringConstraints

from rollcall.api.schemas import Strict
from rollcall.domain.enums import RequestStatus
from rollcall.print_requests.interface import (
    COLLECTION_DESCRIPTION_MAX,
    COLLECTION_NAME_MAX,
    CollectionDetail,
    CollectionRequest,
    CollectionRow,
    Owner,
)


class CollectionIn(Strict):
    """A collection's name and description, when creating or editing it. The name is
    trimmed, and unique among its owner's collections without regard to case."""

    name: Annotated[str, StringConstraints(max_length=COLLECTION_NAME_MAX)]
    description: Annotated[str, StringConstraints(max_length=COLLECTION_DESCRIPTION_MAX)] = ""


class CollectionOwnerIn(Strict):
    owner_id: int = Field(description="The account to hand the collection to")


class OwnerOut(BaseModel):
    id: int
    username: str


class CollectionRowOut(BaseModel):
    id: int
    name: str
    # Null once the owner's account is deleted.
    owner: OwnerOut | None
    last_activity: datetime


class CollectionRequestOut(BaseModel):
    id: int
    title: str
    status: RequestStatus
    # The requester's username.
    requester: str
    can_open: bool = Field(description="May open the request: its requester, Editors and Admins")


class CollectionOut(BaseModel):
    id: int
    name: str
    description: str
    owner: OwnerOut | None
    created_at: datetime
    last_activity: datetime
    can_edit: bool = Field(description="May rename it, edit its description and delete it")
    can_change_owner: bool = Field(description="May hand it to another owner")
    # Its requests, the last put in first.
    requests: list[CollectionRequestOut]


def _owner_out(owner: Owner | None) -> OwnerOut | None:
    return OwnerOut(id=owner.id, username=owner.username) if owner is not None else None


def collection_row_out(row: CollectionRow) -> CollectionRowOut:
    return CollectionRowOut(
        id=row.id, name=row.name, owner=_owner_out(row.owner), last_activity=row.last_activity
    )


def collection_out(detail: CollectionDetail) -> CollectionOut:
    return CollectionOut(
        id=detail.id,
        name=detail.name,
        description=detail.description,
        owner=_owner_out(detail.owner),
        created_at=detail.created_at,
        last_activity=detail.last_activity,
        can_edit=detail.can_edit,
        can_change_owner=detail.can_change_owner,
        requests=[
            CollectionRequestOut.model_validate(r, from_attributes=True) for r in detail.requests
        ],
    )
