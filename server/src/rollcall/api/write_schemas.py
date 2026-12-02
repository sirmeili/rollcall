"""Request bodies for changes made in the web app, and the answer to a manual action."""

from enum import StrEnum
from typing import Annotated

from pydantic import (
    AfterValidator,
    AwareDatetime,
    BaseModel,
    Field,
    StrictInt,
    StringConstraints,
)

from rollcall.api.read_schemas import EventOut, SpoolDetail
from rollcall.api.schemas import Strict
from rollcall.services.prices import MAX_PRICE_MINOR


def _blank_is_none(value: str | None) -> str | None:
    if value is None:
        return None
    value = value.strip()
    return value or None


Location = Annotated[str | None, StringConstraints(max_length=100), AfterValidator(_blank_is_none)]
Notes = Annotated[str | None, StringConstraints(max_length=2000), AfterValidator(_blank_is_none)]
Name = Annotated[str, StringConstraints(strip_whitespace=True, min_length=1, max_length=100)]
Threshold = Annotated[int, Field(ge=0, le=1000, description="Low on stock at or below; 0 is off")]
NearlyOut = Annotated[
    int, Field(ge=0, le=100, description="Open spools at or below this AMS % are nearly out")
]
AlmostGone = Annotated[
    int,
    Field(
        ge=0,
        le=100,
        description="Open spools at or below this AMS % are almost gone; 0 is off, otherwise "
        "lower than the nearly-out %",
    ),
]
PriceMinor = Annotated[
    StrictInt,
    Field(
        ge=0,
        le=MAX_PRICE_MINOR,
        description="Whole minor units of the currency (cents for USD), 0 to 10,000,000",
    ),
]
Rgba = Annotated[str, StringConstraints(pattern=r"^[0-9A-Fa-f]{8}$"), AfterValidator(str.upper)]
FilamentType = Annotated[str, StringConstraints(strip_whitespace=True, min_length=1, max_length=32)]


class ManualActionType(StrEnum):
    RECEIVED = "received"
    OPENED = "opened"
    EMPTY = "empty"


class SpoolUpdate(Strict):
    """Only the fields sent change; send null or "" to clear one."""

    location: Location = None
    notes: Notes = None
    net_weight_g: int | None = Field(default=None, description="Admins only: 1 to 10,000 g")
    grams_left_g: int | None = Field(
        default=None, description="Admins only: 0 to the net weight; can't be cleared"
    )
    spool_price_minor: PriceMinor | None = Field(
        default=None,
        description="The spool's own price; null clears it, so it takes its product's default",
    )


class BulkLocation(Strict):
    spool_ids: Annotated[list[int], Field(min_length=1, max_length=500)]
    location: Location = None


class ManualAction(Strict):
    action: ManualActionType
    occurred_at: AwareDatetime | None = Field(
        default=None, description="When it happened; defaults to now. Not in the future."
    )


class ManualSpool(Strict):
    """Manual entry: a spool whose tag cannot be read yet, recorded as received."""

    product_id: int
    received_at: AwareDatetime | None = None
    location: Location = None
    notes: Notes = None


class ProductCreate(Strict):
    """A provisional product, for manual entry before any of its tags is scanned."""

    display_name: Name
    filament_type: FilamentType
    color_rgba: Rgba
    low_stock_threshold: Threshold = 0
    nearly_out_pct: NearlyOut = 15
    almost_gone_pct: AlmostGone = 5


CatalogColor = Annotated[str, StringConstraints(min_length=1, max_length=36)]


class ProductUpdate(Strict):
    display_name: Name | None = None
    low_stock_threshold: Threshold | None = None
    nearly_out_pct: NearlyOut | None = None
    almost_gone_pct: AlmostGone | None = None
    default_price_minor: PriceMinor | None = Field(
        default=None, description="The price of a spool of it; null clears it"
    )
    catalog_color: CatalogColor | None = Field(
        default=None,
        description="A catalog color's UUID links the product by hand; null clears the manual "
        "link; left out, the link is unchanged",
    )


class SameProductIn(Strict):
    candidate_id: int = Field(description="The candidate product the scanned product is")


class AcceptAsNewIn(Strict):
    spool_price_minor: PriceMinor | None = Field(
        default=None, description="The spool's own price; null or left out sets none"
    )


class ActionResult(BaseModel):
    outcome: str = Field(description="applied, already_in_state or flagged")
    event: EventOut
    spool: SpoolDetail
