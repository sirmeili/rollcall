/** The new print request form, filled in from a share. The title stays empty: shared text is
 * never guessed into it. */

import type { OpenableShare } from "#lib/phone/bridge.ts";
import { blankForm, type RequestForm } from "#lib/requests/form.ts";
import { firstWebAddress } from "#lib/share/share.ts";

export function requestFormFrom(share: OpenableShare): RequestForm {
  const form = blankForm();
  if (share.kind === "text") form.link = firstWebAddress(share.text) ?? "";
  return form;
}
