/** Words for what a print job used on a spool (#356): the grams that count, where they
 * came from, and the other figures beside them. */

import type { SlotUsage, UsageSource } from "#lib/api/job-usage.ts";

/** The most a correction may give, as the server checks it. */
export const USAGE_MAX_G = 10_000;

const SOURCE_LABELS: Record<UsageSource, string> = {
  ams: "AMS",
  estimate: "Estimate",
  unknown: "Unknown",
  admin: "Set by hand",
};

/** "50 g", or "—" when unknown. */
export function usedText(usage: SlotUsage): string {
  return usage.used_g === null ? "—" : `${usage.used_g} g`;
}

/** Where the grams came from: "Estimate", or "Set by dana" for a hand figure. */
export function sourceText(usage: SlotUsage): string {
  if (usage.source === "admin" && usage.corrected_by) return `Set by ${usage.corrected_by}`;
  return SOURCE_LABELS[usage.source];
}

/** The figures kept beside the one used, side by side: the AMS figure as measured (which
 * can be negative), and the estimate. A figure is left out where it is the one used. */
export function besideTexts(usage: SlotUsage): string[] {
  const found: string[] = [];
  const amsUsed = usage.source === "ams" && usage.ams_g !== null && usage.ams_g >= 0;
  if (usage.ams_g !== null && !amsUsed) found.push(`AMS ${usage.ams_g} g`);
  if (usage.estimate_g !== null && usage.source !== "estimate") {
    found.push(`Estimate ${usage.estimate_g} g`);
  }
  return found;
}
