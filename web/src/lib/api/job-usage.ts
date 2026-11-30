/** What a print job used on each spool (#356), and correcting it by hand. */

import { api } from "#lib/api/client.ts";

/** Where the grams that count came from. */
export type UsageSource = "ams" | "estimate" | "unknown" | "admin";

/** What a print job used on one spool, as the Printer page's job slots carry it. */
export interface SlotUsage {
  spool_id: number;
  /** The grams that count; null when unknown. */
  used_g: number | null;
  source: UsageSource;
  /** Measured by the AMS, as measured: can be 0 or negative; null when the AMS doesn't
   * measure the spool. */
  ams_g: number | null;
  /** The job's share of its request's holds on the spool's product; null when unlinked. */
  estimate_g: number | null;
  /** Who set the grams by hand, and when. */
  corrected_by: string | null;
  corrected_at: string | null;
}

/** What a request's print job used on one spool, with the spool's product. */
export interface SpoolUsage extends SlotUsage {
  product_name: string;
  color_rgba: string;
}

/** Set the grams a print job used on a spool (0 to 10,000), for a signed-in Editor or
 * Admin. Answers the job's usage, every spool's. */
export function correctUsage(jobId: number, spoolId: number, grams: number): Promise<SpoolUsage[]> {
  return api<SpoolUsage[]>(`/print-jobs/${jobId}/usage/${spoolId}`, {
    method: "PUT",
    body: { grams },
  });
}
