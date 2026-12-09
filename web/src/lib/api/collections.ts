/** Calls for collections (server/src/rollcall/api/collections.py): groups of print requests
 * and print jobs (ADR-0031), for signed-in Requesters, Editors and Admins. */

import { api } from "#lib/api/client.ts";
import type { RequestStatus } from "#lib/api/requests.ts";
import type { PrintJobResult } from "#lib/api/print-jobs.ts";
import type { FilamentCost, GramsUsed } from "#lib/api/stats.ts";

/** Who a collection belongs to. */
export interface Owner {
  id: number;
  username: string;
}

export interface CollectionRow {
  id: number;
  name: string;
  /** Null once the owner's account is deleted. */
  owner: Owner | null;
  last_activity: string;
  /** In alphabetical order. */
  labels: string[];
}

/** A request in a collection, as its page lists it. */
export interface CollectionRequest {
  id: number;
  title: string;
  status: RequestStatus;
  /** The requester's username. */
  requester: string;
  /** May open the request: its requester, Editors and Admins. */
  can_open: boolean;
  /** Its print jobs' filament costs over every attempt; null until one has ended. */
  filament_cost: FilamentCost | null;
}

/** A print job put in the collection directly, such as a test print (#419). */
export interface CollectedJob {
  id: number;
  /** The printer's name as it was. */
  printer_name: string;
  name: string | null;
  started_at: string;
  ended_at: string | null;
  result: PrintJobResult | null;
  /** Provisional ("about") while its spool isn't Empty; null while it runs. */
  grams_used: GramsUsed | null;
}

/** Print jobs' grams used and filament cost added up (#420). */
export interface JobTotals {
  grams: number;
  /** Some of it is on a spool not yet Empty, so it may change: shown as "about". */
  provisional: boolean;
  /** The cost of the grams on priced spools, in minor units of the currency. */
  known_minor: number;
  /** Print jobs with grams on a spool with no price: the cost is "at least". */
  unpriced_jobs: number;
}

/** A collection's totals, every attempt of each request and failed print jobs included. */
export interface CollectionTotals {
  /** The print jobs put in directly, such as test prints. */
  direct: JobTotals;
  /** Its requests' print jobs. */
  requests: JobTotals;
  total: JobTotals;
}

export interface Collection {
  id: number;
  name: string;
  description: string;
  owner: Owner | null;
  created_at: string;
  last_activity: string;
  /** May rename it, edit its description and delete it. */
  can_edit: boolean;
  /** May hand it to another owner: Editors and Admins. */
  can_change_owner: boolean;
  /** Its requests, the last put in first. */
  requests: CollectionRequest[];
  /** The print jobs put in it directly, newest first. */
  print_jobs: CollectedJob[];
  totals: CollectionTotals;
  /** In alphabetical order; put on and taken off by whoever may edit it. */
  labels: string[];
}

/** A collection's name and description, when creating or editing it. */
export interface CollectionBody {
  name: string;
  description: string;
}

/** The Collections page's filters (#422). Left out, every collection the caller can see. */
export interface CollectionQuery {
  /** Only collections with every one of them, without regard to case. */
  labels?: string[];
  /** "me", "everyone" or a user's ID: for Editors and Admins, a Requester only ever gets
   * their own. */
  owner?: "me" | "everyone" | number;
}

/** An owner's share of the Collections page's totals; a null owner for the collections with
 * none. */
export interface OwnerTotals {
  owner: Owner | null;
  totals: CollectionTotals;
}

/** The totals of the collections that match the Collections page's filters. */
export interface FilteredTotals {
  totals: CollectionTotals;
  /** For an Editor or Admin asking for everyone, each owner's, by username, no owner last;
   * otherwise empty. */
  owners: OwnerTotals[];
}

function collectionQuery(query: CollectionQuery): string {
  const params = new URLSearchParams();
  for (const label of query.labels ?? []) params.append("label", label);
  if (query.owner !== undefined) params.append("owner", String(query.owner));
  const text = params.toString();
  return text ? `?${text}` : "";
}

/** The caller's own collections, or every one for Editors and Admins, that match the query,
 * most recently active first. */
export function listCollections(
  signal?: AbortSignal,
  query: CollectionQuery = {},
): Promise<CollectionRow[]> {
  return api<CollectionRow[]>(`/collections${collectionQuery(query)}`, { signal });
}

/** The totals of the collections `listCollections` gives for the same query. */
export function listCollectionTotals(
  query: CollectionQuery,
  signal?: AbortSignal,
): Promise<FilteredTotals> {
  return api<FilteredTotals>(`/collections/totals${collectionQuery(query)}`, { signal });
}

/** The collections the caller may put a request in, for the picker: their own, or every one
 * for Editors and Admins, most recently active first. */
export function listCollectionChoices(signal?: AbortSignal): Promise<CollectionRow[]> {
  return api<CollectionRow[]>("/collections/choices", { signal });
}

export function getCollection(id: number): Promise<Collection> {
  return api<Collection>(`/collections/${id}`);
}

export function createCollection(body: CollectionBody): Promise<Collection> {
  return api<Collection>("/collections", { method: "POST", body });
}

export function editCollection(id: number, body: CollectionBody): Promise<Collection> {
  return api<Collection>(`/collections/${id}`, { method: "PATCH", body });
}

/** Hand the collection to another account: Editors and Admins. */
export function changeCollectionOwner(id: number, ownerId: number): Promise<Collection> {
  return api<Collection>(`/collections/${id}/owner`, {
    method: "PUT",
    body: { owner_id: ownerId },
  });
}

/** Delete the collection; what is in it is kept. */
export function deleteCollection(id: number): Promise<void> {
  return api<void>(`/collections/${id}`, { method: "DELETE" });
}

/** Replace the collection's labels: its owner, Editors and Admins. Each is matched without
 * regard to case and kept as first typed. */
export function labelCollection(id: number, labels: string[]): Promise<Collection> {
  return api<Collection>(`/collections/${id}/labels`, { method: "PUT", body: { labels } });
}

/** Type-ahead: labels on collections the caller can see that start with `prefix`. */
export function listCollectionLabels(prefix: string, signal?: AbortSignal): Promise<string[]> {
  return api<string[]>(`/collections/labels?prefix=${encodeURIComponent(prefix)}`, { signal });
}

/** Put a print job that has ended and belongs to no request in the collection, moving it
 * from any other: Editors and Admins. */
export function putPrintJobIn(id: number, jobId: number): Promise<Collection> {
  return api<Collection>(`/collections/${id}/print-jobs/${jobId}`, { method: "PUT" });
}

/** Take a print job put in the collection out of it: Editors and Admins. */
export function takePrintJobOut(id: number, jobId: number): Promise<Collection> {
  return api<Collection>(`/collections/${id}/print-jobs/${jobId}`, { method: "DELETE" });
}
