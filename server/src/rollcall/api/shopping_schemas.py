"""The shopping list as the web app reads it, and the changes Editors and Admins make."""

from datetime import datetime
from typing import Annotated, Literal, Self

from pydantic import BaseModel, Field, StringConstraints, model_validator

from rollcall.api.read_schemas import ProductDetail
from rollcall.api.schemas import Strict
from rollcall.domain.enums import ShoppingAction
from rollcall.services.grams import MAX_NET_WEIGHT_G
from rollcall.services.shopping_list import SizeFrom

# More than anyone would buy at once; it only stops absurd input.
MAX_SPOOLS = 999

# Who made a shopping list record, as each `by` gives it.
MADE_BY = (
    'a username, or the machine token\'s name, even once revoked; "a token" for the admin'
    " token or a machine token before tokens were recorded"
)


class LowStockReasonOut(BaseModel):
    kind: Literal["low_stock"] = "low_stock"
    spools: int = Field(description="Enough spools to stop being low: threshold - sealed + 1")
    sealed: int
    threshold: int


class RequestReasonOut(BaseModel):
    kind: Literal["request"] = "request"
    request_id: int | None = Field(
        description="The request, for people allowed to see it; otherwise null"
    )
    title: str | None = Field(
        description="The request's title, for people allowed to see it; otherwise null, read "
        "as a print request"
    )
    short_g: int = Field(description="How many grams it is short")


class HandReasonOut(BaseModel):
    kind: Literal["hand"] = "hand"
    id: int
    spools: int
    by: str = Field(description=f"Who added them: {MADE_BY}")
    at: datetime


ReasonOut = Annotated[
    LowStockReasonOut | RequestReasonOut | HandReasonOut, Field(discriminator="kind")
]


class SizeOut(BaseModel):
    grams: int
    source: SizeFrom = Field(
        description="chosen on the item, the last spool received's net weight, the catalog "
        "color's size, or the default 1000 g"
    )


class ShoppingHistoryEntryOut(BaseModel):
    action: ShoppingAction
    spools: int | None = Field(description="The spools the action concerned, if any")
    size_g: int | None = Field(description="The size in grams it concerned, if any")
    on_order: int = Field(description="The item's on order once it was done")
    by: str = Field(description=f"Who did it: {MADE_BY}")
    at: datetime


class ShoppingListItemOut(BaseModel):
    product: ProductDetail
    to_buy: int = Field(description="need - on order, never below 0")
    need: int = Field(description="The spools its reasons add up to")
    on_order: int = Field(description="Spools ordered and not yet arrived")
    reasons: list[ReasonOut] = Field(
        description="Low stock first, then the requests short of it, then hand-added, oldest first"
    )
    size: SizeOut = Field(
        description="The size the requests' grams, added up, are rounded up to spools with"
    )
    shopping_history: list[ShoppingHistoryEntryOut] = Field(
        description="The most recent entries, newest first"
    )
    dismissed_need: int | None = Field(
        description="The need it was dismissed at; null when it is not dismissed"
    )
    new_since_dismissal: int | None = Field(
        description="How many spools more it needs than when it was dismissed, once that is more"
    )


class LineOut(BaseModel):
    name: str = Field(description="The filament line, such as PLA Basic")
    to_buy: int = Field(description="The line's items' to buy, added up")
    items: list[ShoppingListItemOut] = Field(description="By product name")


class SuggestedColorOut(BaseModel):
    """A suggested catalog color. Its fields are null once the catalog has dropped it."""

    uuid: str
    name: str | None
    line: str | None = Field(description="The filament line, such as PLA Basic")
    hexes: list[str] | None = Field(description="RRGGBB, the main color first")
    bambu_code: str | None


class SuggestionOut(BaseModel):
    """An open suggestion: of a product, or of a catalog color no product was linked to."""

    id: int
    product: ProductDetail | None
    catalog_color: SuggestedColorOut | None
    spools: int
    by: str = Field(description=f"Who suggested it: {MADE_BY}")
    at: datetime


class ShoppingListOut(BaseModel):
    suggestions: list[SuggestionOut] = Field(
        description="Open suggestions, oldest first; they count toward nothing"
    )
    lines: list[LineOut] = Field(description="By name")
    not_in_catalog: list[ShoppingListItemOut] = Field(
        description="Products with no catalog link, by name"
    )
    store_address: str = Field(description="The store Find in store searches, no trailing slash")
    dismissed: list[ShoppingListItemOut] = Field(
        description="Dismissed items still hidden: no more is needed than when dismissed. By name"
    )


class HandReasonIn(Strict):
    """Spools to add by hand to exactly one of a product or a catalog color (its OFDB UUID).
    A catalog color with no linked product gets a "From the catalog" one."""

    product_id: int | None = None
    catalog_color: Annotated[str, StringConstraints(max_length=36)] | None = None
    spools: int = Field(ge=1, le=MAX_SPOOLS)

    @model_validator(mode="after")
    def one_of(self) -> Self:
        if (self.product_id is None) == (self.catalog_color is None):
            raise ValueError("give a product_id or a catalog_color, not both")
        return self


class OrderedIn(Strict):
    """Spools just ordered, added to the item's on order."""

    spools: int = Field(ge=1, le=MAX_SPOOLS)


class OnOrderIn(Strict):
    """The item's on order, set by hand to fix a typo or a cancelled order."""

    on_order: int = Field(ge=0, le=MAX_SPOOLS)


class SizeIn(Strict):
    """The size to turn the item's requests' grams into spools with."""

    size_g: int = Field(ge=1, le=MAX_NET_WEIGHT_G)


class SuggestionIn(HandReasonIn):
    """Spools to suggest of exactly one of a product or a catalog color (its OFDB UUID). A
    catalog color gets no product until an Editor or Admin adds the suggestion."""
