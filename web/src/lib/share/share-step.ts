/** What a share opens for the signed-in user: the choice screen, a form, or a message when
 * nothing can open. What is offered follows the user's role and Requester permission. */

import type { Me } from "#lib/api/types.ts";
import type { Share } from "#lib/phone/bridge.ts";
import { canSubmit } from "#lib/requests/access.ts";
import { firstWebAddress } from "#lib/share/share.ts";

/** The forms a share can open: the new print request form, or the shopping list's Add form
 * (Suggest for a Viewer). */
export type ShareForm = "request" | "shopping";

/** The share page: the choice screen, or a message, before any form opens. */
export const SHARE_PATH = "/share";

/** The page each form is on. */
export const SHARE_FORM_PATHS: Record<ShareForm, string> = {
  request: "/requests/new",
  shopping: "/shopping-list",
};

export const NO_ADDRESS = "RollCall can take a file or a link.";
export const NOT_REQUESTER = "You can't submit print requests.";
/** A share on a phone that isn't paired is dropped with this, not kept through Pairing. */
export const SET_UP_FIRST = "Set up RollCall first.";
/** A shared file RollCall couldn't read, with no link in the share to fall back on. Only a
 * Requester sees it: anyone else couldn't submit the file anyway. */
export const UNREADABLE = "RollCall couldn't read that file.";

export type ShareStep =
  /** Nothing opens; the message says why. */
  | { kind: "message"; message: string }
  /** A link shared by a Requester: Print request or Filament. */
  | { kind: "choose" }
  /** Straight to a form. */
  | { kind: "open"; form: ShareForm };

export function shareStep(share: Share, user: Me): ShareStep {
  if (share.kind !== "text") {
    if (!canSubmit(user)) return { kind: "message", message: NOT_REQUESTER };
    return share.kind === "file"
      ? { kind: "open", form: "request" }
      : { kind: "message", message: UNREADABLE };
  }
  if (firstWebAddress(share.text) === null) return { kind: "message", message: NO_ADDRESS };
  return canSubmit(user) ? { kind: "choose" } : { kind: "open", form: "shopping" };
}
