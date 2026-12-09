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

/** A fake-fetch route answer that waits until the test settles it, with a value or a
 * Response. */
export function later(): { answer: () => Promise<unknown>; settle: (value: unknown) => void } {
  let settle!: (value: unknown) => void;
  const promise = new Promise<unknown>((resolve) => (settle = resolve));
  return { answer: () => promise, settle };
}

/** Lets answers already settled reach the page. */
export async function flush(): Promise<void> {
  await new Promise((settled) => setTimeout(settled, 20));
}

/** A server failure, as the API answers it. */
export function serverTrouble(): Response {
  return new Response(JSON.stringify({ detail: "Server trouble" }), { status: 500 });
}

/** The totals of a collection that holds nothing. */
export const NO_TOTALS: CollectionTotals = {
  direct: jobTotals(0, 0),
  requests: jobTotals(0, 0),
  total: jobTotals(0, 0),
};
