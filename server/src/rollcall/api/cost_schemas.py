"""Filament cost as the API returns it (#89), on a print request and its print jobs (#385). The
stats give it the same way (`server-rs/src/stats/tally.rs`)."""

from pydantic import BaseModel, Field

from rollcall.services.filament_cost import Tally


class FilamentCostOut(BaseModel):
    known_minor: int = Field(
        description="The cost of the grams on priced spools, in minor units of the currency"
    )
    unpriced_grams: int = Field(
        description="Grams on spools with no price or no net weight: not counted as free"
    )
    provisional: bool = Field(
        description='Some of it is on a spool not yet Empty, so it may change: shown as "about"'
    )


def cost_out(tally: Tally) -> FilamentCostOut:
    return FilamentCostOut(
        known_minor=round(tally.known_minor),
        unpriced_grams=round(tally.unpriced_grams),
        provisional=tally.provisional,
    )
