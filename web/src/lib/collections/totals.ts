/** A collection's totals as its page shows them (#420), and the Collections page's over
 * several collections. */

import type { JobTotals } from "#lib/api/collections.ts";
import { formatPrice } from "#lib/money.ts";

/** "$3.30", "about $3.30" while a spool is still Open, or "at least $3.00 · 2 print jobs with
 * no price" when some print jobs have no price (never counted as free). */
export function totalCostText(totals: JobTotals): string {
  const known = formatPrice(totals.known_minor);
  const n = totals.unpriced_jobs;
  if (n > 0)
    return `at least ${known} · ${n} ${n === 1 ? "print job" : "print jobs"} with no price`;
  return totals.provisional ? `about ${known}` : known;
}
