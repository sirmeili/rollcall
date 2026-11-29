/** Words for the Printer page: job states and results. */

import type { JobState, PrintJobOut, PrintJobResult } from "#lib/api/print-jobs.ts";

export const JOB_STATE_LABELS: Record<JobState, string> = {
  preparing: "Preparing",
  printing: "Printing",
  paused: "Paused",
  finished: "Finished",
  failed: "Failed",
};

const RESULT_LABELS: Record<PrintJobResult, string> = {
  finished: "Finished",
  failed: "Failed",
  end_not_seen: "End not seen",
};

/** A recent job's result, or "Printing" while it runs. */
export function resultLabel(job: PrintJobOut): string {
  return job.result ? RESULT_LABELS[job.result] : "Printing";
}

/** The class a result chip takes: its result, or "running". */
export function resultClass(job: PrintJobOut): string {
  return job.result ?? "running";
}

/** "18 of 40", or "18" when the total is not known; "—" before any layer is reported. */
export function layerText(layer: number | null, total: number | null): string {
  if (layer === null) return "—";
  return total ? `${layer} of ${total}` : String(layer);
}

/** "6 min", or "—" when not reported. */
export function timeLeftText(minutes: number | null): string {
  return minutes === null ? "—" : `${minutes} min`;
}
