"""The filament suggested for each of a model file's model filaments: the in-stock products
closest to its color, as the Catalog page finds similar colors. Worked out with the stock as
it is now, and never stored; a model filament with no color gets none."""

from dataclasses import dataclass

from sqlalchemy.orm import Session

from rollcall.print_requests.model_details import ModelDetails
from rollcall.services.catalog_read import SimilarColor, similar_in_stock


@dataclass(frozen=True)
class SuggestedDetails:
    """A 3MF's details, and each model filament's suggested in-stock products by its number."""

    details: ModelDetails
    suggestions: dict[int, list[SimilarColor]]


def suggested_details(
    session: Session, details: ModelDetails | None, cutoff: float
) -> SuggestedDetails | None:
    """The details with each model filament's suggestions; None when there are no details."""
    if details is None:
        return None
    filaments = details.model_filaments
    colored = [(f.number, f.color, f.type or "") for f in filaments if f.color]
    found = similar_in_stock(session, [(color, kind) for _, color, kind in colored], cutoff)
    by_number: dict[int, list[SimilarColor]] = {f.number: [] for f in filaments}
    by_number.update((n, similar) for (n, _, _), similar in zip(colored, found, strict=True))
    return SuggestedDetails(details, by_number)
