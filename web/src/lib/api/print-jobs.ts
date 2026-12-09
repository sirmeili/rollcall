/** The Printer page's data: each printer's current job and the recent print jobs (Editors
 * and Admins). */

import { api } from "#lib/api/client.ts";
import type { SlotUsage } from "#lib/api/job-usage.ts";
import type { Progress, RequestStatus } from "#lib/api/requests.ts";

export type JobState = "preparing" | "printing" | "paused" | "finished" | "failed";

export type PrintJobResult = "finished" | "failed" | "end_not_seen";

/** A result a person may give a print job: correcting one, or settling an end not
 * seen. */
export type CorrectedResult = Exclude<PrintJobResult, "end_not_seen">;

export interface SlotInUse {
  ams_index: number;
  tray_index: number;
  color_rgba: string | null;
  product_name: string | null;
}

/** A print request the Printer page names, with its current attempt's progress. */
export interface JobRequest {
  id: number;
  title: string;
  status: RequestStatus;
  progress: Progress | null;
}

/** The job as the printer last reported it. */
export interface CurrentJob {
  /** The print job recorded for it, to link it to a request; null until recorded. */
  id: number | null;
  name: string | null;
  state: JobState;
  /** 0 to 100; null before the first layer. */
  percent: number | null;
  layer: number | null;
  total_layers: number | null;
  remaining_minutes: number | null;
  slot: SlotInUse | null;
  /** The print request the job belongs to, if any. */
  request: JobRequest | null;
}

export interface PrinterNow {
  id: number;
  name: string;
  online: boolean;
  last_report_at: string | null;
  current_job: CurrentJob | null;
  /** The request its next print job will belong to, if one is marked. */
  next_to_print: JobRequest | null;
}

export interface JobSlot {
  ams_index: number;
  tray_index: number;
  spool_id: number | null;
  product_name: string | null;
  color_rgba: string | null;
  /** What the job used on that spool; null when the AMS didn't know the spool. */
  usage: SlotUsage | null;
}

/** Whose use a print job linked to no request is, set by hand (#378). */
export interface JobPerson {
  user_id: number;
  username: string;
  /** Who set it; null once that account is gone. */
  set_by: string | null;
  set_at: string;
}

/** An account a print job's person can be. */
export interface PersonChoice {
  id: number;
  username: string;
}

/** The collection a print job was put in directly (#419), whose owner's use it is. */
export interface JobCollection {
  id: number;
  name: string;
  /** The owner's username; null once their account is deleted. */
  owner: string | null;
}

export interface PrintJobOut {
  id: number;
  /** Null once the printer is removed. */
  printer_id: number | null;
  /** The printer's name as it was. */
  printer_name: string;
  name: string | null;
  started_at: string;
  ended_at: string | null;
  /** Null while it runs. */
  result: PrintJobResult | null;
  /** Whether a person corrected its result. */
  result_corrected: boolean;
  slots: JobSlot[];
  /** The print request it belongs to, if any. */
  request: JobRequest | null;
  /** Whose use it is, set by hand on a job linked to no request; null when Unassigned. */
  person: JobPerson | null;
  /** The collection it was put in directly; it then has no person. */
  collection: JobCollection | null;
}

export function listCurrentJobs(): Promise<PrinterNow[]> {
  return api<PrinterNow[]>("/printers/current-jobs");
}

/** Newest first: every printer's, or one printer's. */
export function listPrintJobs(printerId?: number): Promise<PrintJobOut[]> {
  return api<PrintJobOut[]>(
    printerId === undefined ? "/print-jobs" : `/print-jobs?printer_id=${printerId}`,
  );
}

/** Correct a print job's result to finished or failed, or settle one whose end wasn't seen.
 * A job of an open request recounts it. */
export function correctPrintJob(id: number, result: CorrectedResult): Promise<void> {
  return api<void>(`/print-jobs/${id}/result`, { method: "PUT", body: { result } });
}

/** Who a print job's person can be: every account that isn't disabled. */
export function listPeople(): Promise<PersonChoice[]> {
  return api<PersonChoice[]>("/print-jobs/people");
}

/** Set the person on a print job linked to no request, or clear it (null), for a signed-in
 * Editor or Admin. A job linked to a request is refused: it is its requester's. */
export function setJobPerson(id: number, userId: number | null): Promise<PrintJobOut> {
  return api<PrintJobOut>(`/print-jobs/${id}/person`, {
    method: "PUT",
    body: { user_id: userId },
  });
}
