"""Turn database rows into the response bodies in `read_schemas`."""

from rollcall.api.read_schemas import (
    CatalogLinkOut,
    Counts,
    OpenSpool,
    ProductDetail,
    ProductSummary,
)
from rollcall.db.models import Product
from rollcall.services.catalog_links import CatalogLink, catalog_link
from rollcall.services.holds import ProductGrams
from rollcall.services.queries import ProductCounts, is_nearly_out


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
