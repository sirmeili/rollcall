/** Shared setup for the tests of the Products list: who is signed in, two products, the
 * widths the list is tested at, and finding and expanding a product's row. */

import { screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { session } from "#lib/auth/session.svelte.ts";
import type { Role } from "#lib/roles.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me, product, summary } from "./fixtures.ts";

export function signedInAs(role: Role): void {
  session.user = me(role, { currency: "USD" });
  session.loaded = true;
}

/** A PLA product from a tag, linked to its catalog color, with every value set. */
export const BLACK = summary({
  product: product({
    id: 1,
    display_name: "Black PLA Basic",
    filament_type: "PLA",
    color_rgba: "000000FF",
    low_stock_threshold: 2,
    nearly_out_pct: 15,
    almost_gone_pct: 5,
    default_price_minor: 1999,
    catalog_link: {
      uuid: "var-black",
      name: "Black",
      line: "PLA Basic",
      hexes: ["000000"],
      bambu_code: "10101",
      how: "tag",
      in_catalog: true,
      linked_by: null,
      linked_at: null,
      was_line: null,
      was_name: null,
      tag_link_exists: true,
    },
  }),
  counts: { sealed: 1, open: 1, empty: 3, unknown: 0 },
  on_order: 3,
});

/** A PETG product added by hand, with no spools, nothing on order and the values off. */
export const WHITE = summary({
  product: product({
    id: 2,
    display_name: "Jade White PETG",
    filament_type: "PETG",
    color_rgba: "F5F5F0FF",
    low_stock_threshold: 0,
    nearly_out_pct: 20,
    almost_gone_pct: 0,
    default_price_minor: null,
    provisional: true,
    catalog_link: null,
  }),
  counts: { sealed: 0, open: 0, empty: 0, unknown: 0 },
  on_order: 0,
});

/** A product's row header: the button that expands it. */
export function header(name: string): HTMLElement {
  return screen.getByRole("button", { name: new RegExp(`^${name}`) });
}

/** The expanded detail of a product's row. */
export function detailOf(name: string): HTMLElement {
  const id = header(name).getAttribute("aria-controls");
  return document.getElementById(id!)!;
}

/** The expanded detail of a product's row, after tapping its header once the products are
 * listed. */
export async function expand(name: string): Promise<HTMLElement> {
  await screen.findByRole("list", { name: "Products" });
  await userEvent.click(header(name));
  return detailOf(name);
}

/** The expanded detail of a product's row, expanding it first unless it already is. */
export async function open(name: string): Promise<HTMLElement> {
  await screen.findByRole("list", { name: "Products" });
  if (header(name).getAttribute("aria-expanded") !== "true") await userEvent.click(header(name));
  return detailOf(name);
}

/** The value shown for a term in an expanded row. */
export function valueOf(detail: HTMLElement, term: string): HTMLElement {
  const dt = within(detail).getByText(term, { selector: "dt" });
  return dt.nextElementSibling as HTMLElement;
}

/** The widths the list is tested at: a phone, and anything wider (a tablet or a desktop). */
export const WIDTHS = [
  { width: "on a phone", phone: true },
  { width: "wider than a phone", phone: false },
];

/** Sets the viewport's phone flag for one of WIDTHS. */
export function atWidth(phone: boolean): void {
  viewport().phone = phone;
}
