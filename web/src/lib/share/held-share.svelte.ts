/** The share (GLOSSARY.md) the phone app is working on, held in memory only: never in the
 * phone's storage, so nothing shared is left on the phone.
 *
 * A share arrives (`hold`), the share page chooses the form it opens (`openIn`), and that
 * form takes it once as it opens (`take`). Cancel or Back on the share page or a form opened
 * by a share drops it and goes to the opening screen (`leaveShare`). A newer share replaces
 * the one held. A shared file dropped or replaced before a form takes it is let go of, so its
 * copy leaves the phone's cache; once taken, the form lets go of it.
 */

import { goto } from "$app/navigation";
import { backCloses } from "#lib/phone/back-layer.svelte.ts";
import { bridge, isPhoneFile, type OpenableShare, type Share } from "#lib/phone/bridge.ts";
import { phone } from "#lib/phone/phone-state.svelte.ts";
import { SHARE_FORM_PATHS, type ShareForm } from "#lib/share/share-step.ts";
import { reminderOf } from "#lib/share/share.ts";

class HeldShare {
  share = $state<Share | null>(null);
  /** The form chosen for the share, which may take it. */
  private form: ShareForm | null = null;

  hold(share: Share): void {
    this.letGo();
    this.share = share;
    this.form = null;
  }

  openIn(form: ShareForm): void {
    this.form = form;
  }

  /** The share, if `form` was chosen for it, which then holds it itself; null otherwise, as
   * when the form was opened by hand. */
  take(form: ShareForm): OpenableShare | null {
    const share = this.share;
    if (this.form !== form || share?.kind === "unreadable") return null;
    this.share = null;
    this.form = null;
    return share;
  }

  drop(): void {
    this.letGo();
    this.share = null;
    this.form = null;
  }

  private letGo(): void {
    const share = this.share;
    if (share?.kind === "file" && isPhoneFile(share.file)) bridge().letGo(share.file);
  }
}

export const heldShare = new HeldShare();

/** Open `form` with the held share, in the share page's place in history. */
export function openShareForm(form: ShareForm): Promise<void> {
  heldShare.openIn(form);
  return goto(SHARE_FORM_PATHS[form], { replaceState: true });
}

/** Drop the share and go to the opening screen, or Pairing on a phone that isn't paired. */
export function leaveShare(): Promise<void> {
  heldShare.drop();
  return goto(phone.paired ? phone.openingPath : "/pair", { replaceState: true });
}

/** Call while a page initialises: from now until it unmounts, Back drops the share and goes
 * to the opening screen, as Cancel does. */
export function backLeavesShare(): void {
  backCloses(() => void leaveShare());
}

/** What a form a share opened shows and does: what was shared, as a reminder never sent,
 * and Cancel dropping the share for the opening screen. */
export interface SharedForm {
  reminder: string;
  oncancel: () => void;
}

/** The form's part of `share`, or null for a form opened by hand. */
export function sharedForm(share: OpenableShare | null): SharedForm | null {
  return share ? { reminder: reminderOf(share), oncancel: () => void leaveShare() } : null;
}
