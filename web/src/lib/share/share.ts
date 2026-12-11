/** What a share (GLOSSARY.md) holds, read for the forms it opens. */

import type { OpenableShare } from "#lib/phone/bridge.ts";
import { isWebLink } from "#lib/requests/form.ts";

/** Candidates for a web address: http or https, up to the next space. */
const ADDRESSES = /https?:\/\/\S+/gi;

/** Punctuation that ends a sentence around an address rather than belonging to it. */
const TRAILING = /[.,;:!?'")\]}>]+$/;

/** The first http or https address in shared text, or null when it has none. */
export function firstWebAddress(text: string): string | null {
  for (const [match] of text.matchAll(ADDRESSES)) {
    const address = match.replace(TRAILING, "");
    if (isWebLink(address)) return address;
  }
  return null;
}

/** What the form shows as a reminder of the share: the full shared text, or the shared
 * file's name. It is never sent to the server. */
export function reminderOf(share: OpenableShare): string {
  return share.kind === "text" ? share.text : share.file.name;
}
