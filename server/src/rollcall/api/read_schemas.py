"""Response bodies for the pages of the web app."""

from datetime import datetime

from pydantic import BaseModel, Field


class CatalogLinkOut(BaseModel):
    """A product's catalog link. The color's fields are null when it is no longer in the
    catalog (a manual link to a color OFDB dropped)."""

    uuid: str | None
    name: str | None
    line: str | None = Field(description="The filament line, such as PLA Basic")
    hexes: list[str] | None = Field(description="RRGGBB, the main color first")
    bambu_code: str | None
    how: str = Field(description="tag (automatic) or hand (manual)")
    in_catalog: bool
    linked_by: str | None = Field(
        description="For a manual link: who set it, a username or the machine token's name, "
        'even once revoked; "a token" for the admin token or a machine token before tokens '
        "were recorded"
    )
    linked_at: datetime | None = Field(description="For a manual link: when")
    was_line: str | None = Field(description="No longer in the catalog: the line it was in")
    was_name: str | None = Field(description="No longer in the catalog: the color it was")
    tag_link_exists: bool = Field(
        description="The product's tag gives a catalog color, which clearing a manual link "
        "goes back to"
    )


class ProductDetail(BaseModel):
    id: int
    display_name: str
    filament_type: str
    color_rgba: str = Field(description="RRGGBBAA, for the color swatch")
    material_id: str | None
    variant_id: str | None
    low_stock_threshold: int = Field(description="Low on stock at or below this; 0 is off")
    nearly_out_pct: int = Field(description="An open spool at or below this AMS % is nearly out")
    almost_gone_pct: int = Field(
        description="An open spool at or below this AMS % is almost gone; 0 is off, otherwise "
        "lower than the nearly-out %"
    )
    default_price_minor: int | None = Field(
        description="The price of a spool of it, in minor units of the currency (cents for "
        "USD), for its spools without their own price; null when unknown"
    )
    provisional: bool
    from_ams: bool = Field(description="Made from an AMS report rather than by hand")
    from_catalog: bool = Field(
        description="Made from a catalog color put on the shopping list, until a tag fills it in"
    )
    catalog_link: CatalogLinkOut | None = Field(
        default=None, description="Its catalog color; null when it has none"
    )


class Counts(BaseModel):
    sealed: int = 0
    open: int = 0
    empty: int = 0
    unknown: int = 0


class OpenSpool(BaseModel):
    id: int
    remaining_pct: int | None = Field(description="From the AMS; null until it reports one")
    nearly_out: bool = Field(description="Remaining % known and at or below the product's cutoff")


class ProductSummary(BaseModel):
    """A product with its spool counts: one inventory card."""

    product: ProductDetail
    counts: Counts
    low_stock: bool
    open_spools: list[OpenSpool] = Field(description="Open spools, oldest opened first")
    available_g: int = Field(
        description="About how many grams of its Sealed and Open spools are not held, leaving "
        "out spools whose grams are unknown"
    )
    available_unknown: bool = Field(description="An Open spool's grams are unknown")
    on_order: int = Field(
        description="Spools of the product ordered and not yet received; 0 when it has no "
        "shopping list item. Never one of its spool counts"
    )
