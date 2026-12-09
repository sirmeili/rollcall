"""The rules collections follow, and the changes to them (ADR-0031). Who may make each
change is checked by `Collecting`; these check what was sent.

- a name, after trimming, of 1 to 100 characters, unique among its owner's collections
  without regard to case
- a description, after trimming, of up to 2,000 characters
- an owner, when handed over, is an account that isn't disabled
"""

from dataclasses import dataclass
from datetime import datetime

from sqlalchemy import Select, func, select
from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.db.request_models import (
    COLLECTION_DESCRIPTION_MAX,
    COLLECTION_NAME_MAX,
    Collection,
)
from rollcall.print_requests.refused import Refused

NAME = "name"
DESCRIPTION = "description"
OWNER = "owner_id"

NO_NAME = "Give the collection a name."
NAME_TOO_LONG = f"Keep the name to {COLLECTION_NAME_MAX} characters."
DESCRIPTION_TOO_LONG = f"Keep the description to {COLLECTION_DESCRIPTION_MAX} characters."
NO_SUCH_OWNER = "Choose an account that isn't disabled."
# A collection the caller can't see, or one that isn't there, wherever one is chosen.
NOT_YOUR_COLLECTION = "Choose one of your collections."


@dataclass(frozen=True)
class CollectionFields:
    """A collection's name and description, as sent when creating or editing it."""

    name: str
    description: str = ""

    def cleaned(self) -> "CollectionFields":
        return CollectionFields(self.name.strip(), self.description.strip())


def _name_taken(name: str, owner: User | None, by: User) -> str:
    """Told to the owner as theirs, and to an Editor or Admin naming the owner."""
    whose = (
        "You already have"
        if owner is None or owner.id == by.id
        else f"{owner.username} already has"
    )
    return f"{whose} a collection called {name}."


def _problems(fields: CollectionFields) -> dict[str, str]:
    found = {}
    if not fields.name:
        found[NAME] = NO_NAME
    elif len(fields.name) > COLLECTION_NAME_MAX:
        found[NAME] = NAME_TOO_LONG
    if len(fields.description) > COLLECTION_DESCRIPTION_MAX:
        found[DESCRIPTION] = DESCRIPTION_TOO_LONG
    return found


def _taken(session: Session, owner_id: int | None, name: str, but: int | None) -> bool:
    """Whether the owner already has a collection of that name, in any case, other than
    `but`."""
    if owner_id is None:
        return False
    query = select(Collection.id).where(
        Collection.owner_id == owner_id, func.lower(Collection.name) == name.lower()
    )
    if but is not None:
        query = query.where(Collection.id != but)
    return session.scalar(query.limit(1)) is not None


def create(session: Session, owner: User, fields: CollectionFields, now: datetime) -> Collection:
    """A new collection, owned by `owner`; INVALID with every problem in what was sent."""
    fields = fields.cleaned()
    problems = _problems(fields)
    if NAME not in problems and _taken(session, owner.id, fields.name, None):
        problems[NAME] = _name_taken(fields.name, owner, owner)
    if problems:
        raise Refused.invalid(problems)
    made = Collection(name=fields.name, description=fields.description, owner=owner, created_at=now)
    session.add(made)
    session.flush()
    return made


def edit(
    session: Session, collection: Collection, fields: CollectionFields, by: User, now: datetime
) -> None:
    """Rename the collection and replace its description. A new name counts as activity."""
    fields = fields.cleaned()
    problems = _problems(fields)
    if NAME not in problems and _taken(session, collection.owner_id, fields.name, collection.id):
        problems[NAME] = _name_taken(fields.name, collection.owner, by)
    if problems:
        raise Refused.invalid(problems)
    if fields.name != collection.name:
        collection.name = fields.name
        collection.renamed_at = now
    collection.description = fields.description


def change_owner(session: Session, collection: Collection, owner_id: int, by: User) -> None:
    """Hand the collection to another account; INVALID for one that doesn't exist or is
    disabled, or that already has a collection of its name."""
    owner = session.get(User, owner_id)
    if owner is None or owner.disabled_at is not None:
        raise Refused.invalid({OWNER: NO_SUCH_OWNER})
    if _taken(session, owner.id, collection.name, collection.id):
        raise Refused.invalid({OWNER: _name_taken(collection.name, owner, by)})
    collection.owner = owner


def delete(session: Session, collection: Collection) -> None:
    """Delete the collection. What is in it is kept, taken out of it."""
    session.delete(collection)


def seen_by(query: Select, user: User, every: bool) -> Select:
    """The query kept to the collections the user can see: every one, or their own."""
    return query if every else query.where(Collection.owner_id == user.id)
