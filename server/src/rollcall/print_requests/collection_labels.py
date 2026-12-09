"""The rules labels on collections follow, and the changes to them (#421). Who may make each
change is checked by `Collecting`; these check what was sent.

- a label, after trimming, of 1 to 40 characters, with no commas
- a collection has each label at most once, without regard to case, and at most 20
- a label is shown as first typed: one the collection already has keeps its spelling, and a
  new one takes the spelling it has on the other collections the caller can see, so another
  person's spelling is never revealed
- a label exists only while a collection has it: there is no list of labels apart from them
"""

from sqlalchemy import Select, func, select
from sqlalchemy.orm import Session

from rollcall.db.models import User
from rollcall.db.request_models import LABEL_MAX, LABELS_MAX, Collection, CollectionLabel
from rollcall.print_requests.collections import seen_by
from rollcall.print_requests.refused import Refused

LABELS = "labels"

BLANK = "A label can't be blank."
TOO_LONG = f"Keep each label to {LABEL_MAX} characters."
COMMA = "A label can't have a comma in it."
TOO_MANY = f"Keep to {LABELS_MAX} labels."

# The most labels type-ahead offers at once.
OFFERED_MAX = 20


def _problem(label: str) -> str | None:
    if not label:
        return BLANK
    if len(label) > LABEL_MAX:
        return TOO_LONG
    if "," in label:
        return COMMA
    return None


def _distinct(labels: list[str]) -> list[str]:
    """The labels trimmed, each once without regard to case, as first typed; INVALID with
    the first problem found."""
    kept: dict[str, str] = {}
    for typed in labels:
        label = typed.strip()
        problem = _problem(label)
        if problem is not None:
            raise Refused.invalid({LABELS: problem})
        kept.setdefault(label.lower(), label)
    if len(kept) > LABELS_MAX:
        raise Refused.invalid({LABELS: TOO_MANY})
    return list(kept.values())


def _seen_by(query: Select, user: User, every: bool) -> Select:
    """The query limited to labels on collections the user can see."""
    return seen_by(
        query.join(Collection, CollectionLabel.collection_id == Collection.id), user, every
    )


def _spelling(session: Session, label: str, user: User, every: bool) -> str:
    """The label as first typed on a collection the user can see, or as they typed it."""
    query = _seen_by(select(CollectionLabel.label), user, every).where(
        func.lower(CollectionLabel.label) == label.lower()
    )
    return session.scalar(query.order_by(CollectionLabel.id).limit(1)) or label


def put(
    session: Session, collection: Collection, labels: list[str], user: User, every: bool
) -> None:
    """Make `labels` the collection's labels, putting new ones on and taking the rest off."""
    wanted = _distinct(labels)
    have = {existing.label.lower(): existing for existing in collection.labels}
    keys = {label.lower() for label in wanted}
    collection.labels = [existing for key, existing in have.items() if key in keys] + [
        CollectionLabel(label=_spelling(session, label, user, every))
        for label in wanted
        if label.lower() not in have
    ]


def shown(collection: Collection) -> tuple[str, ...]:
    """The collection's labels in alphabetical order, without regard to case."""
    return tuple(sorted((c.label for c in collection.labels), key=str.lower))


def offered(session: Session, user: User, every: bool, prefix: str) -> list[str]:
    """Labels on collections the user can see that start with `prefix`, without regard to
    case, each once as first typed, in alphabetical order."""
    query = _seen_by(select(CollectionLabel.label), user, every).where(
        func.lower(CollectionLabel.label).startswith(prefix.strip().lower(), autoescape=True)
    )
    first: dict[str, str] = {}
    for label in session.scalars(query.order_by(CollectionLabel.id)):
        first.setdefault(label.lower(), label)
    return sorted(first.values(), key=str.lower)[:OFFERED_MAX]
