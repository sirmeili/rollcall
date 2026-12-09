"""Collections as a caller sees them (ADR-0031): a row on the Collections page, and a
collection's own page with what the caller may do to it."""

from dataclasses import dataclass
from datetime import datetime

from sqlalchemy.orm import Session

from rollcall.auth import Principal
from rollcall.db.models import User
from rollcall.db.request_models import Collection
from rollcall.print_requests.access import manages_collections, may_see_collection
from rollcall.print_requests.collection_activity import last_activity
from rollcall.print_requests.collection_labels import shown


@dataclass(frozen=True)
class Owner:
    """Who a collection belongs to."""

    id: int
    username: str


@dataclass(frozen=True)
class CollectionRow:
    id: int
    name: str
    # None once the owner's account is deleted.
    owner: Owner | None
    last_activity: datetime
    # In alphabetical order, without regard to case.
    labels: tuple[str, ...] = ()


@dataclass(frozen=True)
class CollectionDetail:
    id: int
    name: str
    description: str
    owner: Owner | None
    created_at: datetime
    last_activity: datetime
    # Rename it, edit its description and delete it: its owner, Editors and Admins.
    can_edit: bool
    # Hand it to another owner: Editors and Admins.
    can_change_owner: bool
    # In alphabetical order, without regard to case. Put on and taken off by whoever may
    # edit it.
    labels: tuple[str, ...] = ()


def owner_of(user: User | None) -> Owner | None:
    return Owner(user.id, user.username) if user is not None else None


def rows_of(session: Session, collections: list[Collection]) -> list[CollectionRow]:
    """The collections as rows, by last activity, newest first."""
    activity = last_activity(session, collections)
    rows = [
        CollectionRow(c.id, c.name, owner_of(c.owner), activity[c.id], labels=shown(c))
        for c in collections
    ]
    return sorted(rows, key=lambda row: (row.last_activity, row.id), reverse=True)


def detail_of(session: Session, caller: Principal, collection: Collection) -> CollectionDetail:
    return CollectionDetail(
        id=collection.id,
        name=collection.name,
        description=collection.description,
        owner=owner_of(collection.owner),
        created_at=collection.created_at,
        last_activity=last_activity(session, [collection])[collection.id],
        can_edit=may_see_collection(caller, collection),
        can_change_owner=manages_collections(caller),
        labels=shown(collection),
    )
