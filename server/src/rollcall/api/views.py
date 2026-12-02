"""Turn database rows into the response bodies in `read_schemas`."""

from uuid import UUID

from rollcall.api.read_schemas import (
    AmsSlotRef,
    CatalogLinkOut,
    Counts,
    EventOut,
    OpenSpool,
    ProductDetail,
    ProductSummary,
    SpoolDetail,
    SpoolHeld,
    SpoolRow,
    TagOut,
    UnidentifiedTag,
)
from rollcall.db.models import Event, Product, Spool, Tag
from rollcall.domain.enums import BY_HAND, EventType
from rollcall.services import edits
from rollcall.services.catalog_links import CatalogLink, catalog_link
from rollcall.services.holds import ProductGrams
from rollcall.services.made_by import SOME_TOKEN, made_by
from rollcall.services.prices import effective_price
from rollcall.services.queries import UNKNOWN, ProductCounts, is_nearly_out


def catalog_link_out(link: CatalogLink) -> CatalogLinkOut:
    color = link.color
    return CatalogLinkOut(
        uuid=color.uuid if color else None,
        name=color.name if color else None,
        line=color.line if color else None,
        hexes=color.hexes if color else None,
        bambu_code=color.bambu_code if color else None,
        how=link.how,
        in_catalog=color is not None,
        linked_by=link.linked_by,
        linked_at=link.linked_at,
        was_line=link.was_line,
        was_name=link.was_name,
        tag_link_exists=link.tag_link_exists,
    )


def product_detail(product: Product) -> ProductDetail:
    detail = ProductDetail.model_validate(product, from_attributes=True)
    link = catalog_link(product)
    detail.catalog_link = catalog_link_out(link) if link else None
    return detail


def product_summary(item: ProductCounts, grams: ProductGrams, on_order: int) -> ProductSummary:
    return ProductSummary(
        product=product_detail(item.product),
        counts=Counts(**item.counts),
        low_stock=item.low_stock,
        open_spools=[
            OpenSpool(id=s.id, remaining_pct=s.remaining_pct, nearly_out=is_nearly_out(s))
            for s in item.open_spools
        ],
        available_g=grams.available,
        available_unknown=grams.unknown,
        on_order=on_order,
    )


def ams_slot(spool: Spool) -> AmsSlotRef | None:
    # Normally at most one; if a stale slot lingers, the latest report wins.
    slot = max(spool.slots, key=lambda s: s.updated_at, default=None)
    if slot is None:
        return None
    return AmsSlotRef(
        printer_id=slot.printer_id,
        printer_name=slot.printer.name,
        ams_index=slot.ams_index,
        tray_index=slot.tray_index,
    )


def spool_row(spool: Spool) -> SpoolRow:
    price = effective_price(spool)
    return SpoolRow(
        id=spool.id,
        state=spool.state.value if spool.state else UNKNOWN,
        product=product_detail(spool.product),
        placeholder=spool.tray_uid is None,
        location=spool.location,
        remaining_pct=spool.remaining_pct,
        net_weight_g=spool.net_weight_g,
        grams_left_g=spool.grams_left_g,
        spool_price_minor=spool.spool_price_minor,
        price_minor=price.minor if price else None,
        price_source=price.source.value if price else None,
        received_at=spool.received_at,
        opened_at=spool.opened_at,
        emptied_at=spool.emptied_at,
        ams_slot=ams_slot(spool),
    )


def _reverts(event: Event) -> UUID | None:
    if event.type != EventType.REVERT or not event.payload_json:
        return None
    target = event.payload_json.get("reverts")
    return UUID(target) if target else None


def event_out(event: Event) -> EventOut:
    product = event.spool.product
    return EventOut(
        id=event.id,
        spool_id=event.spool_id,
        product_name=product.display_name,
        color_rgba=product.color_rgba,
        type=event.type.value,
        source=event.source.value,
        occurred_at=event.occurred_at,
        recorded_at=event.recorded_at,
        flagged=event.flagged,
        device_id=event.device_id,
        device_name=event.device.name if event.device else None,
        username=event.user.username if event.user else None,
        token_name=_token_name(event),
        reverts=_reverts(event),
        reverted_by=event.reverted_by,
        can_undo=event.type != EventType.REVERT and event.reverted_by is None,
        can_accept_as_new=edits.can_accept_as_new(event),
        reviewed_at=event.reviewed_at,
        reviewed_by=_reviewed_by(event),
    )


def _reviewed_by(event: Event) -> str | None:
    if event.reviewed_at is None:
        return None
    return made_by(event.reviewer, event.reviewer_token)


def _token_name(event: Event) -> str | None:
    """An event made by hand with no user or machine token recorded is one only a token
    could make: the admin token's, or a machine token's from before tokens were recorded."""
    if event.machine_token is not None:
        return event.machine_token.name
    if event.source in BY_HAND and event.user is None:
        return SOME_TOKEN
    return None


def tag_out(tag: Tag) -> TagOut:
    return TagOut(
        uid=tag.uid,
        first_seen_at=tag.first_seen_at,
        decoded=tag.decoded_json,
        decoder_version=tag.decoder_version,
    )


def spool_detail(spool: Spool, events: list[Event], held: SpoolHeld) -> SpoolDetail:
    tags = sorted(spool.tags, key=lambda t: t.first_seen_at)
    return SpoolDetail(
        **spool_row(spool).model_dump(),
        **held.model_dump(),
        notes=spool.notes,
        tags=[tag_out(t) for t in tags],
        events=[event_out(e) for e in events],
    )


def unidentified_tag(tag: Tag) -> UnidentifiedTag:
    return UnidentifiedTag(
        uid=tag.uid,
        first_seen_at=tag.first_seen_at,
        readable=tag.decoded_json is not None,
        decoded=tag.decoded_json,
    )
