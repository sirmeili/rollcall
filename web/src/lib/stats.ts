/** What the Stats page shows: figures, period names and the note about estimates. */

import type { FilamentCost, GramsUsed, Grouping } from "#lib/api/stats.ts";
import { formatPrice } from "#lib/money.ts";

/** Shown at the top of the Stats page, and beside filament costs elsewhere. */
export const STATS_NOTE =
  "Figures for spools still open are estimates. When a spool is Empty, its print jobs are " +
  "adjusted to match its full weight, and changing a spool's price changes past costs.";

export const GROUPINGS: readonly { value: Grouping; label: string }[] = [
  { value: "day", label: "Day" },
  { value: "week", label: "Week" },
  { value: "month", label: "Month" },
];

const grams = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });

/** "1,050 g", or "about 1,050 g" when it may still change. */
export function gramsText(used: GramsUsed): string {
  const text = `${grams.format(used.grams)} g`;
  return used.provisional ? `about ${text}` : text;
}

/** "$14.20 + 85 g with no price": the known cost, plus the grams on spools with no price
 * (never shown as $0), with "about" when it may still change. */
export function costText(cost: FilamentCost): string {
  const unpriced = `${grams.format(cost.unpriced_grams)} g with no price`;
  let text: string;
  if (cost.unpriced_grams === 0) text = formatPrice(cost.known_minor);
  else if (cost.known_minor === 0) text = unpriced;
  else text = `${formatPrice(cost.known_minor)} + ${unpriced}`;
  return cost.provisional ? `about ${text}` : text;
}

// Period starts are calendar days already in the server's time zone: format them as they are.
const month = new Intl.DateTimeFormat("en-US", {
  month: "short",
  year: "numeric",
  timeZone: "UTC",
});
const day = new Intl.DateTimeFormat("en-US", {
  month: "short",
  day: "numeric",
  year: "numeric",
  timeZone: "UTC",
});

/** "Mar 2026", "Week of Mar 2, 2026" or "Mar 2, 2026" for a period starting on `start`. */
export function periodLabel(start: string, grouping: Grouping): string {
  const date = new Date(`${start}T00:00:00Z`);
  if (grouping === "month") return month.format(date);
  const text = day.format(date);
  return grouping === "week" ? `Week of ${text}` : text;
}

/** Each period's bar height, as a % of the largest (0 when nothing was used). */
export function barHeights(values: number[]): number[] {
  const most = Math.max(0, ...values);
  return values.map((value) => (most > 0 ? (value / most) * 100 : 0));
}

// --- How long spools stay open (#384) ---

const days = new Intl.NumberFormat("en-US", { maximumFractionDigits: 1 });

/** "1 day", "20 days" or "7.5 days". */
export function daysText(count: number): string {
  return `${days.format(count)} ${count === 1 ? "day" : "days"}`;
}
