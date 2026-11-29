"""The filament suggested for each of a model file's model filaments: the in-stock products
closest to its color, as the Catalog page finds similar colors. Worked out with the stock as
it is now, and never stored; a model filament with no color gets none."""

from typing import Any

from sqlalchemy.orm import Session

from rollcall.print_requests.model_details import stored_model_filaments
from rollcall.services.catalog_read import SimilarColor, similar_in_stock


def suggestions(
    session: Session, details: dict[str, Any] | None, cutoff: float
) -> dict[int, list[SimilarColor]]:
    """Each model filament's suggestions, by its number (model_details as JSON)."""
    filaments = stored_model_filaments(details)
    colored = [(f.number, f.color, f.type or "") for f in filaments if f.color]
    found = similar_in_stock(session, [(color, kind) for _, color, kind in colored], cutoff)
    by_number: dict[int, list[SimilarColor]] = {f.number: [] for f in filaments}
    by_number.update((n, similar) for (n, _, _), similar in zip(colored, found, strict=True))
    return by_number
