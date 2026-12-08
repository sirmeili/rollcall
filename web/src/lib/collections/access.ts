/** Who may use collections (ADR-0031). The API enforces the same rules. */

import type { Me } from "#lib/api/types.ts";
import { allows } from "#lib/roles.ts";

/** Editors and Admins see and change every collection, with its owner. */
export function seesEveryCollection(user: Me | null | undefined): boolean {
  return allows(user?.role, "editor");
}

/** The Collections pages are for Requesters, Editors and Admins. */
export function canCollect(user: Me | null | undefined): boolean {
  return !!user && (user.requester || seesEveryCollection(user));
}
