import { render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Role } from "#lib/roles.ts";
import { me, product, summary } from "../test/fixtures.ts";

const stock = vi.hoisted(() => ({ getInventory: vi.fn(), updateProduct: vi.fn() }));
vi.mock("#lib/api/stock.ts", () => stock);
const catalogApi = vi.hoisted(() => ({ getCatalog: vi.fn() }));
vi.mock("#lib/api/catalog.ts", () => catalogApi);

const { session } = await import("#lib/auth/session.svelte.ts");
const ProductsPage = (await import("./products/+page.svelte")).default;

const ORDERED = summary({
  product: product({ id: 1, display_name: "Black PLA Basic", catalog_link: null }),
  on_order: 3,
});
const NOT_ORDERED = summary({
  product: product({
    id: 2,
    display_name: "White PLA",
    color_rgba: "FFFFFFFF",
    catalog_link: null,
  }),
  on_order: 0,
});

function signedInAs(role: Role): void {
  session.user = me(role);
  session.loaded = true;
}

/** The On order cell of a product's row. */
function onOrderCell(name: string) {
  const row = screen
    .getAllByRole("row")
    .find((r) => r.textContent?.includes(name) || within(r).queryByDisplayValue(name));
  const index = screen.getAllByRole("columnheader").findIndex((h) => h.textContent === "On order");
  expect(index).toBeGreaterThan(-1);
  return within(row!).getAllByRole("cell")[index];
}

beforeEach(() => {
  stock.getInventory.mockResolvedValue([ORDERED, NOT_ORDERED]);
  catalogApi.getCatalog.mockResolvedValue({ lines: [] });
});

afterEach(() => {
  vi.resetAllMocks();
});

describe("Products page, On order column", () => {
  it("comes right after Spools", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    await screen.findByRole("table");
    const headers = screen.getAllByRole("columnheader").map((h) => h.textContent);
    expect(headers.indexOf("On order")).toBe(headers.indexOf("Spools") + 1);
  });

  it('shows the number when above 0 and "—" at 0', async () => {
    signedInAs("viewer");
    render(ProductsPage);

    await screen.findByRole("table");
    expect(onOrderCell("Black PLA Basic")).toHaveTextContent(/^3$/);
    expect(onOrderCell("White PLA")).toHaveTextContent(/^—$/);
  });

  it.each<Role>(["viewer", "editor", "admin"])("can't be edited by an %s", async (role) => {
    signedInAs(role);
    render(ProductsPage);

    await screen.findByRole("table");
    for (const name of ["Black PLA Basic", "White PLA"]) {
      const cell = onOrderCell(name);
      expect(within(cell).queryByRole("spinbutton")).toBeNull();
      expect(within(cell).queryByRole("textbox")).toBeNull();
      expect(within(cell).queryByRole("button")).toBeNull();
    }
  });
});
