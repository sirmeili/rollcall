/** Builders for collection tests. */

import type { CollectionTotals, JobTotals } from "#lib/api/collections.ts";

/** Print jobs' totals: settled (not "about") and all priced unless given. */
export function jobTotals(
  grams: number,
  knownMinor: number,
  overrides: Partial<JobTotals> = {},
): JobTotals {
  return { grams, known_minor: knownMinor, unpriced_jobs: 0, provisional: false, ...overrides };
}

/** The totals of a collection that holds nothing. */
export const NO_TOTALS: CollectionTotals = {
  direct: jobTotals(0, 0),
  requests: jobTotals(0, 0),
  total: jobTotals(0, 0),
};
