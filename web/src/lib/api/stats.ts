/** Stats (#89): grams used and spools emptied per period, for every role. */

import { api } from "#lib/api/client.ts";

/** How periods are grouped, in the server's time zone; weeks start on Monday. */
export type Grouping = "day" | "week" | "month";

/** Grams used, and whether any of it is on a spool not yet Empty (shown as "about"). */
export interface GramsUsed {
  grams: number;
  provisional: boolean;
}

export interface StatsPeriod {
  /** The period's first day, as "2026-03-01". */
  start: string;
  grams_used: GramsUsed;
  spools_emptied: number;
}

// --- How long spools stay open (#384) ---

export interface StatsProduct {
  id: number;
  display_name: string;
  color_rgba: string;
}

/** A product's median days from Opened to Empty over its spools emptied in the range. */
export interface OpenDuration {
  product: StatsProduct;
  median_days: number;
  spools: number;
}

/** A spool Open now, with whole days since it was Opened in the server's time zone. */
export interface OpenNowSpool {
  spool_id: number;
  product: StatsProduct;
  location: string | null;
  opened_at: string;
  days_open: number;
}

export interface StatsOut {
  from: string;
  to: string;
  group: Grouping;
  grams_used: GramsUsed;
  spools_emptied: number;
  periods: StatsPeriod[];
  /** By product name. */
  open_durations: OpenDuration[];
  /** Oldest first, whatever the range. */
  open_now: OpenNowSpool[];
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
