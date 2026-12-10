/** A product's fields as Products shows them, in the table and on a phone: the words that
 * name each input, its limits and hint, and how a value reads when it can't be edited. */

import type { Product } from "#lib/api/types.ts";
import { currencySymbol, formatPrice } from "#lib/money.ts";
import { NAME_LENGTH } from "#lib/product-names.ts";

/** A whole-number field of a product. */
export type NumberField = "low_stock_threshold" | "nearly_out_pct" | "almost_gone_pct";

export interface NumberFieldInfo {
  /** Names the input: its visible label on a phone, and the start of its accessible name. */
  label: string;
  /** The input's limits, as attributes. */
  limits: { min: number; max: number; step: number };
  hint: string;
}

export const NUMBER_FIELDS: Record<NumberField, NumberFieldInfo> = {
  low_stock_threshold: {
    label: "Low-stock threshold",
    limits: { min: 0, max: 1000, step: 1 },
    hint: "Sealed spools. 0 turns the low-stock alert off.",
  },
  nearly_out_pct: {
    label: "Nearly-out %",
    limits: { min: 0, max: 100, step: 1 },
    hint: "An open spool at or below this AMS % is marked nearly out.",
  },
  almost_gone_pct: {
    label: "Almost-gone %",
    limits: { min: 0, max: 100, step: 1 },
    hint: "A lower AMS %, for when a spool is about to run out. 0 turns it off.",
  },
};

/** The whole-number fields, in the order Products shows them. */
export const NUMBER_FIELD_KEYS = Object.keys(NUMBER_FIELDS) as NumberField[];

export const NAME_FIELD = {
  label: "Display name",
  maxlength: NAME_LENGTH,
  hint: `Up to ${NAME_LENGTH} characters.`,
};

export const PRICE_FIELD = {
  hint: "What a spool of it costs, for its spools without a price of their own. Empty for none.",
};

/** "Default price ($)": names the default price input, in the user's currency. */
export function priceLabel(): string {
  return `Default price (${currencySymbol()})`;
}

/** A whole-number field's value read-only: "off" for a low-stock threshold or almost-gone
 * % of 0, and a % after a percentage. */
export function numberText(product: Product, field: NumberField): string {
  const value = product[field];
  if (field === "low_stock_threshold") return value ? String(value) : "off";
  if (field === "almost_gone_pct" && value === 0) return "off";
  return `${value}%`;
}

/** The default price read-only: the amount, or "—" for none. */
export function priceText(product: Product): string {
  const minor = product.default_price_minor;
  return minor === null ? "—" : formatPrice(minor);
}
