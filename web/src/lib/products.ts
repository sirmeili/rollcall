/** Editing products on the Products page: one draft per row, each row saved on its own. */

import type { ProductChanges } from "#lib/api/stock.ts";
import type { Product, ProductSummary } from "#lib/api/types.ts";
import { hexText } from "#lib/format.ts";
import { parsePrice, priceInput } from "#lib/money.ts";
import { NAME_LENGTH } from "#lib/product-names.ts";

/** Form values, as typed. Number inputs bind to numbers, or null when cleared. */
export interface Draft {
  display_name: string;
  low_stock_threshold: number | null;
  nearly_out_pct: number | null;
  almost_gone_pct: number | null;
  /** The default price as typed, such as "24.99"; "" for none. */
  default_price: string;
  /** A staged manual catalog link from the Catalog color dialog: a catalog color's UUID,
   * null to clear the manual link, or undefined for no change. */
  catalog_color?: string | null;
  /** The catalog name a picked color staged, so a later pick can tell whether the row's
   * name is still that one or was edited since. */
  picked_name?: string;
}

export function draftOf(product: Product): Draft {
  return {
    display_name: product.display_name,
    low_stock_threshold: product.low_stock_threshold,
    nearly_out_pct: product.nearly_out_pct,
    almost_gone_pct: product.almost_gone_pct,
    default_price: priceInput(product.default_price_minor),
  };
}

function wholeIn(value: number | null, max: number): value is number {
  return value !== null && Number.isInteger(value) && value >= 0 && value <= max;
}

/** A draft's field that a person types in. */
export type DraftField =
  "display_name" | "low_stock_threshold" | "nearly_out_pct" | "almost_gone_pct" | "default_price";

/** What is wrong with a draft, and the field at fault. */
export interface DraftFault {
  field: DraftField;
  text: string;
}

/** What is wrong with a draft and which field is at fault, or null. Limits match the
 * server's. */
export function draftFault(draft: Draft): DraftFault | null {
  const fault = (field: DraftField, text: string): DraftFault => ({ field, text });
  const name = draft.display_name.trim();
  if (!name) return fault("display_name", "Enter a name.");
  if (name.length > NAME_LENGTH) {
    return fault("display_name", `Names are at most ${NAME_LENGTH} characters.`);
  }
  if (!wholeIn(draft.low_stock_threshold, 1000)) {
    return fault("low_stock_threshold", "Low at: a whole number, 0 to 1000.");
  }
  if (!wholeIn(draft.nearly_out_pct, 100)) {
    return fault("nearly_out_pct", "Nearly out: a whole number, 0 to 100.");
  }
  if (!wholeIn(draft.almost_gone_pct, 100)) {
    return fault("almost_gone_pct", "Almost gone: a whole number, 0 to 100.");
  }
  if (draft.almost_gone_pct !== 0 && draft.almost_gone_pct >= draft.nearly_out_pct) {
    return fault("almost_gone_pct", "Almost gone: lower than Nearly out, or 0 for off.");
  }
  if (parsePrice(draft.default_price) === undefined) {
    return fault("default_price", "Default price: an amount like 24.99.");
  }
  return null;
}

/** What is wrong with a draft, or null. */
export function draftProblem(draft: Draft): string | null {
  return draftFault(draft)?.text ?? null;
}

/** The fields that differ from the saved product, or null if none do. */
export function changesFor(product: Product, draft: Draft): ProductChanges | null {
  const changes: ProductChanges = {};
  const name = draft.display_name.trim();
  if (name !== product.display_name) changes.display_name = name;
  if (draft.low_stock_threshold !== product.low_stock_threshold) {
    changes.low_stock_threshold = draft.low_stock_threshold ?? undefined;
  }
  if (draft.nearly_out_pct !== product.nearly_out_pct) {
    changes.nearly_out_pct = draft.nearly_out_pct ?? undefined;
  }
  if (draft.almost_gone_pct !== product.almost_gone_pct) {
    changes.almost_gone_pct = draft.almost_gone_pct ?? undefined;
  }
  const price = parsePrice(draft.default_price);
  if (price !== undefined && price !== product.default_price_minor) {
    changes.default_price_minor = price;
  }
  if (draft.catalog_color !== undefined) changes.catalog_color = draft.catalog_color;
  return Object.keys(changes).length ? changes : null;
}

/** A row's draft once its saved values move from `base` to `next`: a field still holding
 * its value in `base` takes the one in `next`, and a field holding anything else (typed text
 * not yet saved) keeps it. */
export function keepTyped(draft: Draft, base: Draft, next: Draft): Draft {
  const out: Draft = { ...next };
  for (const key of Object.keys(draft) as (keyof Draft)[]) {
    if (draft[key] !== base[key]) copyField(out, draft, key);
  }
  return out;
}

function copyField<K extends keyof Draft>(to: Draft, from: Draft, key: K): void {
  to[key] = from[key];
}

/** Whether a product matches a search on Products on a phone: on its display name, filament
 * type or hex color, ignoring case and a leading "#". */
export function matchesSearch(product: Product, query: string): boolean {
  const text = query.trim().toLowerCase().replace(/^#/, "");
  return [product.display_name, product.filament_type, hexText(product.color_rgba)].some((field) =>
    field.toLowerCase().includes(text),
  );
}

/** The DOM id of a product's row on a phone, which ?product= scrolls into view. */
export function productRowId(productId: number): string {
  return `product-${productId}`;
}

/** The DOM id of the expanded detail of a product's row on a phone. */
export function productDetailId(productId: number): string {
  return `product-detail-${productId}`;
}

export function spoolCount(item: ProductSummary): number {
  const { sealed, open, empty, unknown } = item.counts;
  return sealed + open + empty + unknown;
}

/** How many of a product's open spools are nearly out. */
export function nearlyOutCount(item: ProductSummary): number {
  return item.open_spools.filter((spool) => spool.nearly_out).length;
}

/** A product's on order on Products: the number, or "—" when nothing is on order. */
export function onOrderCell(item: ProductSummary): string {
  return item.on_order > 0 ? String(item.on_order) : "—";
}

/** Where a product came from: a scanned tag, or, until one of its tags is scanned, the AMS,
 * a catalog color put on the shopping list, or someone adding it by hand. */
export function sourceText(
  product: Product,
): "From tag" | "From the AMS" | "From the catalog" | "Added by hand" {
  if (!product.provisional) return "From tag";
  if (product.from_ams) return "From the AMS";
  return product.from_catalog ? "From the catalog" : "Added by hand";
}
