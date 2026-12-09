/** Calls for collections (server/src/rollcall/api/collections.py): groups of print requests
 * and print jobs (ADR-0031), for signed-in Requesters, Editors and Admins. */

import { api } from "#lib/api/client.ts";
import type { RequestStatus } from "#lib/api/requests.ts";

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
}

/** A collection's name and description, when creating or editing it. */
export interface CollectionBody {
  name: string;
  description: string;
}

/** The caller's own collections, or every one for Editors and Admins, most recently active
 * first. */
export function listCollections(signal?: AbortSignal): Promise<CollectionRow[]> {
  return api<CollectionRow[]>("/collections", { signal });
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
