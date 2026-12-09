"""The Collections page's filters and totals (#422): the collections the caller can see,
filtered by labels and by owner, and the totals of those that match, broken down by owner
for everyone.

- several labels match the collections with all of them (AND), each without regard to case
- the owner is "me", "everyone" (every collection the caller can see) or one user's ID; a
  Requester sees only their own collections whatever is asked
"""

from dataclasses import dataclass, field
from typing import Literal

from sqlalchemy import func, select
from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.db.request_models import Collection, CollectionLabel
from rollcall.print_requests.collection_totals import CollectionTotals, totals_of
from rollcall.print_requests.collection_views import Owner, owner_of

ME = "me"
EVERYONE = "everyone"


@dataclass(frozen=True)
class CollectionFilter:
    # A collection matches when it has every one of them, without regard to case.
    labels: tuple[str, ...] = ()
    # "me", "everyone" the caller can see, or one user's ID.
    owner: int | Literal["me", "everyone"] = EVERYONE


@dataclass(frozen=True)
class OwnerTotals:
    # None for the collections whose owner's account is deleted.
    owner: Owner | None
    totals: CollectionTotals


@dataclass(frozen=True)
class FilteredTotals:
    """The totals of the matching collections, and for everyone, of each owner's."""

    totals: CollectionTotals
    # By username without regard to case, collections with no owner last; empty unless an
    # Editor or Admin asked for everyone.
    owners: list[OwnerTotals] = field(default_factory=list)


def matching(
    session: Session, user: User, every: bool, wanted: CollectionFilter
) -> list[Collection]:
    """The collections the user can see (every one, or their own) that match the filter."""
    query = select(Collection)
    if not every:
        query = query.where(Collection.owner_id == user.id)
    if wanted.owner == ME:
        query = query.where(Collection.owner_id == user.id)
    elif wanted.owner != EVERYONE:
        query = query.where(Collection.owner_id == wanted.owner)
    for label in {label.strip().lower() for label in wanted.labels}:
        query = query.where(
            Collection.id.in_(
                select(CollectionLabel.collection_id).where(
                    func.lower(CollectionLabel.label) == label
                )
            )
        )
    return list(session.scalars(query))


def filtered_totals(
    session: Session, collections: list[Collection], every: bool, wanted: CollectionFilter
) -> FilteredTotals:
    """The collections' totals, and each owner's when `every` collection may be seen and
    everyone's were asked for."""
    total = totals_of(session, collections)
    if not every or wanted.owner != EVERYONE:
        return FilteredTotals(total)
    groups: dict[int | None, list[Collection]] = {}
    for collection in collections:
        groups.setdefault(collection.owner_id, []).append(collection)
    owners = [
        OwnerTotals(owner_of(group[0].owner), totals_of(session, group))
        for group in groups.values()
    ]
    owners.sort(key=lambda o: (o.owner is None, o.owner.username.lower() if o.owner else ""))
    return FilteredTotals(total, owners)
