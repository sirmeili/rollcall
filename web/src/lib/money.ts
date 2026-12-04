/** Prices: whole minor units (cents for USD) of the household's one currency, set by an
 * Admin in Settings. Display only: nothing is ever converted. */

import { session } from "#lib/auth/session.svelte.ts";

/** The highest price the server takes, in minor units (server/src/rollcall/services/prices.py). */
export const MAX_PRICE_MINOR = 10_000_000;

const DEFAULT_CURRENCY = "USD";

/** The household's currency, such as USD: the signed-in user's, else the one a paired phone
 * was handed with its device token. */
export function currency(): string {
  return session.user?.currency || session.deviceCurrency || DEFAULT_CURRENCY;
}

// The server only saves three-letter codes, and Intl formats any of them (one it doesn't
// know shows as the code, such as "XYZ 24.99").
function formatter(code: string): Intl.NumberFormat {
  return new Intl.NumberFormat("en-US", { style: "currency", currency: code });
}

/** How many minor-unit digits the currency has: 2 for USD, 0 for JPY. */
export function minorDigits(code: string = currency()): number {
  return formatter(code).resolvedOptions().maximumFractionDigits ?? 2;
}

/** The currency's symbol, such as $ or €, for labels. */
export function currencySymbol(code: string = currency()): string {
  return (
    formatter(code)
      .formatToParts(0)
      .find((p) => p.type === "currency")?.value ?? code
  );
}

/** "$24.99" from 2499 minor units. */
export function formatPrice(minor: number, code: string = currency()): string {
  return formatter(code).format(minor / 10 ** minorDigits(code));
}

/** "24.99" from 2499: a price as typed in a field; "" for none. */
export function priceInput(minor: number | null, code: string = currency()): string {
  if (minor === null) return "";
  return (minor / 10 ** minorDigits(code)).toFixed(minorDigits(code));
}

/** Minor units from a typed amount such as "24.99" or "24.5"; null for an empty field, or
 * undefined when it isn't an amount the server takes. */
export function parsePrice(text: string, code: string = currency()): number | null | undefined {
  const value = text.trim();
  if (!value) return null;
  const digits = minorDigits(code);
  const pattern = digits ? new RegExp(`^(\\d+)(?:\\.(\\d{0,${digits}}))?$`) : /^(\d+)$/;
  const match = pattern.exec(value);
  if (!match) return undefined;
  const minor = Number(match[1]) * 10 ** digits + Number((match[2] ?? "").padEnd(digits, "0") || 0);
  return minor <= MAX_PRICE_MINOR ? minor : undefined;
}
