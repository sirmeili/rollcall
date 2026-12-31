"""Possible duplicates: Review asks a person whether a product a scan just made is the same as
a "From the catalog" product, when the tag's catalog chain could not tell. Finding and deciding
them is in the Rust front door (`server-rs/src/shopping_list/duplicates.rs`).
"""

from sqlalchemy import select
from sqlalchemy.orm import Session, selectinload

from rollcall.db.shopping_models import PossibleDuplicate
from rollcall.domain.enums import DuplicateState


def open_duplicates(session: Session) -> list[PossibleDuplicate]:
    """The possible duplicates waiting for a person, newest first."""
    query = (
        select(PossibleDuplicate)
        .where(PossibleDuplicate.state == DuplicateState.OPEN)
        .options(selectinload(PossibleDuplicate.candidates))
        .order_by(PossibleDuplicate.created_at.desc(), PossibleDuplicate.id.desc())
    )
    return list(session.scalars(query))
