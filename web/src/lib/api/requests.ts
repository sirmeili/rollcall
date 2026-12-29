/** Calls for print requests (server/src/rollcall/api/requests.py). */

import {
  accessHeaders,
  api,
  API_TIMEOUT_MS,
  ApiError,
  apiUrl,
  CSRF_HEADER,
  errorMessage,
  notifyUnauthorized,
  parseAnswer,
  requestInit,
} from "#lib/api/client.ts";
import type { SimilarColor } from "#lib/api/catalog.ts";
import type { SpoolUsage } from "#lib/api/job-usage.ts";
import type { PrintJobResult } from "#lib/api/print-jobs.ts";
import type { FilamentCost } from "#lib/api/stats.ts";
import { bridge, isPhoneFile, type PhoneFile, type UploadFile } from "#lib/phone/bridge.ts";

export type Priority = "urgent" | "normal" | "no_rush";
export type RequestStatus =
  | "submitted"
  | "approved"
  | "waiting_on_filament"
  | "queued"
  | "printing"
  | "done"
  | "picked_up"
  | "rejected"
  | "cancelled"
  | "failed";
export type ModelKind = "3mf" | "stl";
/** What a request has for its model; "notes" when only its notes say where it is. */
export type ModelSource = "file" | "link" | "both" | "notes";

export interface Requester {
  id: number;
  username: string;
}

export interface Swatch {
  name: string;
  /** RRGGBB, the main color first. */
  hexes: string[];
}

/** The current attempt's print jobs: "finished of job_count printed · failed failed". */
export interface Progress {
  finished: number;
  failed: number;
  job_count: number;
}

export interface RequestRow {
  id: number;
  title: string;
  quantity: number;
  /** YYYY-MM-DD */
  needed_by: string | null;
  priority: Priority;
  status: RequestStatus;
  requester: Requester;
  model: ModelSource;
  choices: Swatch[];
  created_at: string;
  /** While the current attempt has a print job; null otherwise. */
  progress: Progress | null;
}

export interface ModelFile {
  name: string;
  size: number;
  kind: ModelKind;
  /** Not on the server's disk (say, after a restore onto a fresh volume). */
  missing: boolean;
}

/** Grams held on one spool for a filament choice. Its `id` names it when changing holds. */
export interface Hold {
  id: number;
  spool_id: number;
  product_id: number;
  product_name: string;
  grams: number;
}

/** A short choice's product's shopping list item: on the list, partly ordered (`on_order`
 * of `need` spools) or ordered. */
export interface ShoppingStage {
  stage: "on_list" | "partly_ordered" | "ordered";
  /** Names the item on the shopping list. */
  product_id: number;
  on_order: number;
  need: number;
}

/** One filament choice, with the stock and catalog as they are now. */
export interface Choice {
  /** Names the choice in Approve's grams. */
  id: number;
  kind: "product" | "catalog_color";
  note: string;
  /** The product's name, or the catalog color's name and line. */
  name: string;
  hexes: string[];
  material: string | null;
  product_id: number | null;
  sealed: number | null;
  open: number | null;
  catalog_color: string | null;
  /** A catalog color's own name ("Black") and its filament line's ("PLA Basic"). */
  color_name: string | null;
  line: string | null;
  bambu_code: string | null;
  /** False: the catalog has dropped it since it was chosen. */
  in_catalog: boolean;
  multi_color: boolean;
  similar: SimilarColor[];
  /** The model filament it is assigned to, by its number in the model file; null: unassigned. */
  model_filament: number | null;
  /** For Admins only, and left out for anyone else: what Approve pre-fills, the assigned
   * model filament's grams times the quantity; null when unassigned or the file has no grams
   * for it (a project file). */
  suggested_grams?: number | null;
  /** Held in full, while the request is Approved, Waiting on Filament or Queued; else null.
   * The only word on holds a requester gets. */
  held: boolean | null;
  /** The rest are for Editors and Admins only, and null for anyone else. The grams for the
   * whole quantity, from Approve (null until then). */
  grams: number | null;
  /** Grams not yet held, while the request is Approved, Waiting on Filament or Queued. */
  short_g: number | null;
  holds: Hold[] | null;
  /** Grams not held of the product it would be held on (0 with none). */
  available_g: number | null;
  /** While it is short, its product's shopping list item stage, for anyone who may see the
   * request; null once the item is gone or dismissed. */
  shopping: ShoppingStage | null;
}

export type HistoryKind =
  | "submitted"
  | "edited"
  | "priority_changed"
  | "status_changed"
  | "photo_added"
  | "photo_removed"
  | "holds_changed"
  | "next_to_print"
  | "unmarked"
  | "job_count_changed"
  | "job_linked"
  | "job_unlinked"
  | "result_corrected"
  | "collection_added"
  | "collection_moved"
  | "collection_removed";

export interface HistoryEntry {
  kind: HistoryKind;
  username: string | null;
  /** The machine token that made it, even once revoked; "a token" for one with no user or
   * token that isn't automatic (the admin token's, or a token's from before tokens were
   * recorded). */
  token_name: string | null;
  at: string;
  /** An edit's changed fields. */
  fields: string[] | null;
  /** A priority change's old and new priority, or a status change's old and new status. */
  from_value: string | null;
  to_value: string | null;
  /** The note or reason, or the name of a photo added or removed. */
  note: string | null;
  /** Made by RollCall itself, with no one, such as the move on after Approve. */
  automatic: boolean;
  /** The printer whose print job made an automatic move. A mark's printer is `to_value`. */
  printer_name: string | null;
  /** The collection it was taken out of or moved from, and put or moved in, by their names
   * then. */
  from_collection?: string | null;
  to_collection?: string | null;
}

/** The collection a request is in. */
export interface RequestCollection {
  id: number;
  name: string;
  /** May open the collection: its owner, Editors and Admins. */
  can_open: boolean;
}

/** One of a request's print jobs. */
export interface RequestJob {
  id: number;
  name: string | null;
  /** The printer's name as it was when the job ran. */
  printer_name: string;
  started_at: string;
  ended_at: string | null;
  /** Null while it runs. */
  result: PrintJobResult | null;
  /** Whether a person corrected its result. */
  result_corrected: boolean;
  /** What it used on each spool, by slot; empty while it runs. Null for a caller who
   * doesn't run printing, such as a Requester. */
  usage: SpoolUsage[] | null;
  /** Its grams used priced as Stats prices them; null while it runs. */
  filament_cost: FilamentCost | null;
}

export interface AttemptJobs {
  attempt: number;
  /** Newest first. */
  jobs: RequestJob[];
}

/** A printer the request is Next to print on. */
export interface Mark {
  printer_id: number;
  printer_name: string;
}

/** A move the caller may make now. */
export interface Move {
  to_status: RequestStatus;
  /** Its note is a reason, which may not be left empty. */
  reason_required: boolean;
  /** Up to 4 photos of the finished print may be saved with it. */
  photos: boolean;
}

/** A photo of the finished print. */
export interface Photo {
  id: string;
  name: string;
  uploaded_at: string;
}

/** A photo uploaded and waiting to be saved with a request. */
export interface PhotoUpload {
  id: string;
  name: string;
}

/** The slicer a 3MF says wrote it. */
export interface Slicer {
  name: string;
  version: string | null;
}

/** One build plate of a 3MF. */
export interface ModelPlate {
  /** 1-based, as the slicer numbers it. */
  number: number;
  /** The slicer's estimates for this plate; null when the file isn't sliced. */
  seconds: number | null;
  grams: number | null;
  /** The objects printed on it. */
  objects: string[];
}

/** One filament the model uses, by its 1-based number in the file. */
export interface ModelFilament {
  number: number;
  type: string | null;
  /** RRGGBB. */
  color: string | null;
  /** Its grams on each plate rounded up, then added up; null when the file isn't sliced. */
  grams: number | null;
  /** The in-stock products closest to its color, closest first, as the Catalog page finds
   * similar colors; empty with no color. */
  similar: SimilarColor[];
}

/** A part of a project file's object, on its plate, printed in one model filament. */
export interface ModelPart {
  name: string;
  plate: number;
  model_filament: number;
}

/** What RollCall read from a 3MF when it was uploaded. */
export interface ModelDetails {
  parser_version: number;
  slicer: Slicer | null;
  /** The slicer's estimates of grams and time are in the file. */
  sliced: boolean;
  plates: ModelPlate[];
  model_filaments: ModelFilament[];
  /** A project file's parts; a sliced file has none. */
  parts: ModelPart[];
  /** What couldn't be read, or isn't in the file. */
  warnings: string[];
}

export interface PrintRequest {
  id: number;
  title: string;
  notes: string;
  quantity: number;
  needed_by: string | null;
  priority: Priority;
  link: string | null;
  status: RequestStatus;
  requester: Requester;
  file: ModelFile | null;
  /** The model file's details; null with no file, an STL, or a 3MF that couldn't be read. */
  model_details: ModelDetails | null;
  /** Oldest first. */
  photos: Photo[];
  choices: Choice[];
  /** Newest first. */
  history: HistoryEntry[];
  created_at: string;
  updated_at: string;
  can_edit: boolean;
  can_change_priority: boolean;
  /** Add and remove photos: a signed-in Admin, while the request is Done or Picked Up. */
  can_change_photos: boolean;
  /** Change its holds: an Admin, signed in or by machine token, while it is Approved,
   * Waiting on Filament or Queued; an Editor, likewise, while it is Waiting on Filament or
   * Queued (ADR-0028). */
  can_change_holds: boolean;
  /** The moves the caller may make, the main next step first. */
  moves: Move[];
  /** Which try at printing it this is: 1, plus 1 for each Reprint. */
  attempt: number;
  /** The store Find in store searches. */
  store_address: string;
  /** How many finished print jobs the current attempt needs before it is Done. */
  job_count: number;
  /** While the current attempt has a print job; null otherwise. */
  progress: Progress | null;
  /** Every attempt's print jobs, the current attempt first. */
  print_jobs: AttemptJobs[];
  /** Its print jobs' filament costs added up over every attempt, failed jobs and reprints
   * included; null until one has ended. */
  filament_cost: FilamentCost | null;
  /** The printers it is Next to print on: for Editors and Admins, empty for anyone else. */
  next_to_print: Mark[];
  /** A signed-in Editor or Admin, while it is Queued, or Waiting on Filament with a job in
   * this attempt. */
  can_mark_next_to_print: boolean;
  /** A signed-in Editor or Admin, while it is Waiting on Filament, Queued or Printing. */
  can_change_job_count: boolean;
  /** Link a print job to it afterwards: a signed-in Editor or Admin, while it is Queued or
   * Waiting on Filament. */
  can_link_print_job: boolean;
  /** Unlink or correct its current attempt's print jobs: a signed-in Editor or Admin, while
   * it is Queued, Waiting on Filament or Printing. */
  can_fix_print_jobs: boolean;
  /** A signed-in Editor or Admin: correct the grams its print jobs used. */
  can_correct_usage: boolean;
  /** The collection it is in, if any. */
  collection: RequestCollection | null;
  /** Put it in a collection, move it or take it out: its requester, Editors and Admins. */
  can_change_collection: boolean;
}

/** A filament choice as sent: a product or a catalog color (its UUID), and the model filament
 * it is assigned to (null: none). */
export type ChoiceIn = ({ product_id: number } | { catalog_color: string }) & {
  note: string;
  model_filament: number | null;
};

export interface RequestIn {
  title: string;
  notes: string;
  quantity: number;
  needed_by: string | null;
  priority: Priority;
  link: string | null;
  choices: ChoiceIn[];
  /** A finished upload to save as the model file, replacing any file it has. */
  upload_id: string | null;
  /** The collection to put it in; null for none. */
  collection_id?: number | null;
}

export interface RequestEdit extends RequestIn {
  remove_file: boolean;
}

export interface Upload {
  id: string;
  name: string;
  size: number;
  kind: ModelKind;
  /** A 3MF's details; null for an STL, or a 3MF whose details couldn't be read. */
  details: ModelDetails | null;
}

/** Active holds every open status; Closed holds Picked Up, Rejected and Cancelled. */
export type RequestTab = "active" | "closed";

export interface RequestQuery {
  tab: RequestTab;
  /** Open statuses to keep; none keeps them all. Only Editors and Admins filter. */
  statuses: RequestStatus[];
  /** Only the caller's own requests. */
  mine: boolean;
  /** Only the requests in this collection, on either tab. Left out for every collection. */
  collection?: number;
}

/** The query string for `GET /requests`, leaving out filters that are off. */
export function requestQuery(query: RequestQuery): string {
  const params = new URLSearchParams({ tab: query.tab });
  for (const status of query.statuses) params.append("status", status);
  if (query.mine) params.set("mine", "true");
  if (query.collection !== undefined) params.set("collection", String(query.collection));
  return `?${params.toString()}`;
}

export function listRequests(query?: RequestQuery, signal?: AbortSignal): Promise<RequestRow[]> {
  return api<RequestRow[]>(`/requests${query ? requestQuery(query) : ""}`, { signal });
}

export function getRequest(id: number): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}`);
}

export function submitRequest(body: RequestIn): Promise<PrintRequest> {
  return api<PrintRequest>("/requests", { method: "POST", body });
}

export function editRequest(id: number, body: RequestEdit): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}`, { method: "PATCH", body });
}

/** Put the request in a collection, move it there, or with null take it out. */
export function setRequestCollection(
  id: number,
  collectionId: number | null,
): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/collection`, {
    method: "PUT",
    body: { collection_id: collectionId },
  });
}

export function changePriority(id: number, priority: Priority): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/priority`, { method: "POST", body: { priority } });
}

/** Move a request to another status, with any photo uploads for a move that takes them.
 * `from` is the status the caller saw it in: if it has moved since, this fails with 409. */
export function moveRequest(
  id: number,
  from: RequestStatus,
  to: RequestStatus,
  note: string,
  photoIds: string[] = [],
  grams?: Record<number, number>,
): Promise<PrintRequest> {
  const body = { from_status: from, to_status: to, note, photo_ids: photoIds };
  return api<PrintRequest>(`/requests/${id}/moves`, {
    method: "POST",
    body: grams ? { ...body, grams } : body,
  });
}

/** Mark a request Next to print on a printer, with its job count: the next print job that
 * starts there is the request's. `from` is the status the caller saw it in. */
export function markNextToPrint(
  id: number,
  from: RequestStatus,
  printerId: number,
  jobCount: number,
): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/next-to-print`, {
    method: "POST",
    body: { from_status: from, printer_id: printerId, job_count: jobCount },
  });
}

/** Change how many finished print jobs the current attempt needs. */
export function setJobCount(
  id: number,
  from: RequestStatus,
  jobCount: number,
): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/job-count`, {
    method: "PUT",
    body: { from_status: from, job_count: jobCount },
  });
}

/** Link a print job that belongs to no request to this one, counting it as if it had been
 * linked live. `from` is the status the caller saw the request in. */
export function linkPrintJob(
  id: number,
  from: RequestStatus,
  jobId: number,
): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/print-jobs`, {
    method: "POST",
    body: { from_status: from, print_job_id: jobId },
  });
}

/** Unlink one of the request's print jobs, putting back the hold share its finish took. */
export function unlinkPrintJob(
  id: number,
  from: RequestStatus,
  jobId: number,
): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/print-jobs/${jobId}?from_status=${from}`, {
    method: "DELETE",
  });
}

/** A change to a request's holds, given the status the caller saw it in. */
export type HoldChange = (from: RequestStatus) => Promise<PrintRequest>;

/** Give a filament choice new grams, holding them again. Like every hold change, `from` is the
 * status the caller saw the request in: if it has moved since, this fails with 409. */
export function setChoiceGrams(
  id: number,
  from: RequestStatus,
  choiceId: number,
  grams: number,
): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/choices/${choiceId}/grams`, {
    method: "PUT",
    body: { from_status: from, grams },
  });
}

/** Hold grams of a Sealed or Open spool, of any product, for a filament choice. */
export function addHold(
  id: number,
  from: RequestStatus,
  choiceId: number,
  spoolId: number,
  grams: number,
): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/choices/${choiceId}/holds`, {
    method: "POST",
    body: { from_status: from, spool_id: spoolId, grams },
  });
}

/** Replace a hold with grams of a spool, the same one or another. */
export function changeHold(
  id: number,
  from: RequestStatus,
  holdId: number,
  spoolId: number,
  grams: number,
): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/holds/${holdId}`, {
    method: "PUT",
    body: { from_status: from, spool_id: spoolId, grams },
  });
}

/** Release a hold. */
export function removeHold(id: number, from: RequestStatus, holdId: number): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/holds/${holdId}?from_status=${from}`, {
    method: "DELETE",
  });
}

/** Save photo uploads with a Done or Picked Up request. */
export function addPhotos(id: number, photoIds: string[]): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/photos`, {
    method: "POST",
    body: { photo_ids: photoIds },
  });
}

/** Remove a photo from a Done or Picked Up request. */
export function removePhoto(id: number, photoId: string): Promise<PrintRequest> {
  return api<PrintRequest>(`/requests/${id}/photos/${photoId}`, { method: "DELETE" });
}

/** Where a request's photo is shown from, full size. */
export function photoUrl(id: number, photoId: string): string {
  return apiUrl(`/requests/${id}/photos/${photoId}`);
}

/** Download a request's photo, for the phone app: its pages are on another site than the
 * server, so an `<img>` there sends neither the session cookie nor the Access headers. An
 * answer that isn't an image, such as Cloudflare Access's sign-in page, reads as "cannot
 * reach", and so does nothing arriving for as long as `api` waits for a whole answer: a
 * photo may be 20 MB, so only silence counts, not a slow connection. */
export async function fetchPhoto(
  id: number,
  photoId: string,
  signal: AbortSignal,
  fetchFn: typeof fetch = fetch,
): Promise<Blob> {
  const url = photoUrl(id, photoId);
  const init = requestInit(url, "GET");
  const silence = new AbortController();
  // Raced, as in `api`: the phone's native HTTP may not honour the abort.
  const soon = <T>(part: Promise<T>): Promise<T> => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<never>((_, reject) => {
      timer = setTimeout(() => {
        silence.abort();
        reject(new Error("timed out"));
      }, API_TIMEOUT_MS);
    });
    return Promise.race([part, late]).finally(() => clearTimeout(timer));
  };
  try {
    const response = await soon(
      fetchFn(url, {
        ...init,
        headers: { ...(init.headers as Record<string, string>), Accept: "image/*" },
        signal: AbortSignal.any([signal, silence.signal]),
      }),
    );
    if (response.status === 401) notifyUnauthorized();
    if (!response.ok) {
      throw new ApiError(response.status, `Request failed (${response.status})`);
    }
    const type = response.headers.get("Content-Type") ?? "";
    if (!type.startsWith("image/") || !response.body) throw new Error("not a photo");
    const reader = response.body.getReader();
    const parts: Uint8Array<ArrayBuffer>[] = [];
    for (;;) {
      const { done, value } = await soon(reader.read());
      if (done) return new Blob(parts, { type });
      parts.push(value);
    }
  } catch (error) {
    if (error instanceof ApiError) throw error;
    throw new ApiError(0, "Cannot reach the server");
  }
}

/** Submitted requests, for the Requests link (Editors and Admins). */
export async function submittedCount(): Promise<number> {
  return (await api<{ submitted: number }>("/requests/count")).submitted;
}

/** Where a request's model file downloads from. */
export function fileUrl(id: number): string {
  return apiUrl(`/requests/${id}/file`);
}

/** The field problems a refused request comes back with (422), or null. */
export function problemsOf(error: unknown): Record<string, string> | null {
  if (!(error instanceof ApiError) || error.status !== 422) return null;
  const detail = error.detail;
  if (detail && typeof detail === "object" && "problems" in detail) {
    return (detail as { problems: Record<string, string> }).problems;
  }
  return null;
}

export interface UploadHandle<T = Upload> {
  done: Promise<T>;
  cancel: () => void;
}

const DROPPED = "The connection dropped";
const CANCELLED = "Upload cancelled";

/** Where a file named `name` is uploaded to under `path`, and the headers it is sent with. */
function uploadRequest(path: string, name: string) {
  const url = apiUrl(`${path}?name=${encodeURIComponent(name)}`);
  const headers: Record<string, string> = {
    Accept: "application/json",
    "Content-Type": "application/octet-stream",
    ...CSRF_HEADER,
    ...accessHeaders(url),
  };
  return { url, headers };
}

/** An upload's answer: its body on a 2xx, else an ApiError whose message is the problem named
 * `field`, if there is one. */
function uploadAnswer<T>(status: number, text: string, field: string): T {
  const body = parseAnswer(text);
  if (status >= 200 && status < 300) return body as T;
  const detail =
    body && typeof body === "object" ? (body as { detail?: unknown }).detail : undefined;
  const problems =
    detail && typeof detail === "object" && "problems" in detail
      ? (detail as { problems: Record<string, string> }).problems
      : null;
  const message = problems?.[field] ?? errorMessage(body, `Upload failed (${status})`);
  throw new ApiError(status, message, detail);
}

/** Send a file as the request body to `path`, reporting progress (0 to 100). XMLHttpRequest
 * rather than fetch, because only it reports upload progress. A refusal's message is the
 * problem named `field`, if there is one. */
function sendFile<T>(
  path: string,
  file: File,
  field: string,
  onprogress: (percent: number) => void,
  Xhr: typeof XMLHttpRequest,
): UploadHandle<T> {
  const xhr = new Xhr();
  const { url, headers } = uploadRequest(path, file.name);
  const done = new Promise<T>((resolve, reject) => {
    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable) onprogress(Math.round((event.loaded / event.total) * 100));
    };
    xhr.onload = () => {
      try {
        resolve(uploadAnswer<T>(xhr.status, xhr.responseText, field));
      } catch (error) {
        reject(error);
      }
    };
    xhr.onerror = () => reject(new ApiError(0, DROPPED));
    xhr.onabort = () => reject(new ApiError(0, CANCELLED));
  });
  xhr.open("POST", url);
  xhr.withCredentials = true;
  for (const [name, value] of Object.entries(headers)) xhr.setRequestHeader(name, value);
  xhr.send(file);
  return { done, cancel: () => xhr.abort() };
}

/** Send a file the phone app holds through the phone's own streamed upload (ADR-0032), with
 * the same results as `sendFile`. Capacitor's native HTTP, which carries XMLHttpRequest in
 * the app, would pass the whole file across the bridge in memory. */
function sendPhoneFile<T>(
  path: string,
  file: PhoneFile,
  field: string,
  onprogress: (percent: number) => void,
): UploadHandle<T> {
  const { url, headers } = uploadRequest(path, file.name);
  const upload = bridge().upload(file, url, headers, onprogress);
  const done = upload.done.then((result) => {
    if ("failed" in result) {
      throw new ApiError(0, result.failed === "cancelled" ? CANCELLED : DROPPED);
    }
    if (result.status === 401) notifyUnauthorized();
    return uploadAnswer<T>(result.status, result.body, field);
  });
  return { done, cancel: () => upload.cancel() };
}

/** Upload a model file as the request body, reporting progress (0 to 100): a browser `File`
 * through XMLHttpRequest, or a file the phone app holds through the phone. */
export function uploadModel(
  file: UploadFile,
  onprogress: (percent: number) => void,
  Xhr: typeof XMLHttpRequest = XMLHttpRequest,
): UploadHandle {
  if (isPhoneFile(file))
    return sendPhoneFile<Upload>("/requests/uploads", file, "file", onprogress);
  return sendFile<Upload>("/requests/uploads", file, "file", onprogress, Xhr);
}

/** Upload a photo of the finished print (an Admin), to save with the Done move or with a
 * Done or Picked Up request. */
export function uploadPhoto(
  file: File,
  Xhr: typeof XMLHttpRequest = XMLHttpRequest,
): Promise<PhotoUpload> {
  return sendFile<PhotoUpload>("/requests/photo-uploads", file, "photo", () => {}, Xhr).done;
}
