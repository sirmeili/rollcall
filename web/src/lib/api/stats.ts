/** Stats (#89): grams used, filament cost and spools emptied per period, use by product and
 * each person's use, for every role. */

import { api } from "#lib/api/client.ts";

/** How periods are grouped, in the server's time zone; weeks start on Monday. */
export type Grouping = "day" | "week" | "month";

/** Grams used, and whether any of it is on a spool not yet Empty (shown as "about"). */
export interface GramsUsed {
  grams: number;
  provisional: boolean;
}

/** A filament cost: the known cost in minor units of the currency, plus the grams on spools
 * with no price (never counted as free), and whether any of it may still change. */
export interface FilamentCost {
  known_minor: number;
  unpriced_grams: number;
  provisional: boolean;
}

export interface StatsPeriod {
  /** The period's first day, as "2026-03-01". */
  start: string;
  grams_used: GramsUsed;
  filament_cost: FilamentCost;
  spools_emptied: number;
}

// --- Use by product, filament line and material (#382) ---

export interface UseProduct {
  id: number;
  display_name: string;
  color_rgba: string;
}

export interface ProductUse {
  product: UseProduct;
  grams_used: GramsUsed;
  filament_cost: FilamentCost;
}

/** A filament line's use (a product with no known line under its material), or a material's. */
export interface GroupUse {
  name: string;
  grams_used: GramsUsed;
  filament_cost: FilamentCost;
}

// --- Each person's use (#383) ---

export interface UsePerson {
  id: number;
  username: string;
}

/** A person's use: a job linked to a print request is its requester's, other jobs their
 * person set by hand. `person` is null for Unassigned. */
export interface PersonUse {
  person: UsePerson | null;
  grams_used: GramsUsed;
  filament_cost: FilamentCost;
}

export interface StatsOut {
  from: string;
  to: string;
  group: Grouping;
  grams_used: GramsUsed;
  filament_cost: FilamentCost;
  spools_emptied: number;
  periods: StatsPeriod[];
  /** Most used first. */
  by_product: ProductUse[];
  by_line: GroupUse[];
  by_material: GroupUse[];
  /** Most used first, then Unassigned; people with no use are left out. */
  by_person: PersonUse[];
}

export interface StatsQuery {
  /** Both days, or neither for the server's default (the last 12 months). */
  from?: string;
  to?: string;
  group: Grouping;
}

/** The query string for `GET /stats`, leaving out the days when not chosen. */
export function statsQuery(query: StatsQuery): string {
  const params = new URLSearchParams();
  if (query.from) params.set("from", query.from);
  if (query.to) params.set("to", query.to);
  params.set("group", query.group);
  return params.toString();
}

export function getStats(query: StatsQuery): Promise<StatsOut> {
  return api<StatsOut>(`/stats?${statsQuery(query)}`);
}
