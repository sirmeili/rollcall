"""Suggestions: a Viewer's ask to buy spools of a product or a catalog color. One counts toward
nothing until an Editor or Admin adds it, which makes it a hand-added reason, or dismisses it.
The Rust front door makes and decides them (`server-rs/src/shopping_list/suggestions.rs`)."""

from dataclasses import dataclass
from datetime import datetime

from sqlalchemy import select
from sqlalchemy.orm import Session

from rollcall.db.models import Product, User
from rollcall.db.shopping_models import Suggestion
from rollcall.domain.enums import SuggestionStatus
from rollcall.services.catalog_links import (
    IndexedColor,
    load_index,
)
from rollcall.services.shopping_list import shopping_history


@dataclass(frozen=True)
class OpenSuggestion:
    """A suggestion waiting for an Editor or Admin: of a product, or of a catalog color no
    product was linked to when it was made."""

    id: int
    product: Product | None
    # The suggested catalog color's UUID, None for a product; and the color, also None once
    # the catalog has dropped it.
    catalog_uuid: str | None
    color: IndexedColor | None
    spools: int
    # Who suggested it: a person, a machine token, or "a token" (made_by).
    by: str
    at: datetime


def open_suggestions(session: Session) -> list[OpenSuggestion]:
    """The suggestions waiting for an Editor or Admin, oldest first."""
    query = (
        select(Suggestion, Product, User)
        .outerjoin(Product, Suggestion.product_id == Product.id)
        .outerjoin(User, Suggestion.suggested_by == User.id)
        .where(Suggestion.status == SuggestionStatus.OPEN)
        .order_by(Suggestion.suggested_at, Suggestion.id)
    )
    found = session.execute(query).all()
    colors = load_index(session).colors if any(s.catalog_uuid for s, _, _ in found) else {}
    return [
        OpenSuggestion(
            id=suggestion.id,
            product=product,
            catalog_uuid=suggestion.catalog_uuid,
            color=colors.get(suggestion.catalog_uuid) if suggestion.catalog_uuid else None,
            spools=suggestion.spools,
            by=shopping_history.by(user, suggestion.suggester_token),
            at=suggestion.suggested_at,
        )
        for suggestion, product, user in found
    ]
