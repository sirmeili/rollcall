import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Role } from "#lib/roles.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me, product, summary } from "../test/fixtures.ts";

const stock = vi.hoisted(() => ({ getInventory: vi.fn(), updateProduct: vi.fn() }));
vi.mock("#lib/api/stock.ts", () => stock);
const catalogApi = vi.hoisted(() => ({ getCatalog: vi.fn() }));
vi.mock("#lib/api/catalog.ts", () => catalogApi);

const { session } = await import("#lib/auth/session.svelte.ts");
const ProductsPage = (await import("./products/+page.svelte")).default;

const BLACK = summary({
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
const WHITE = summary({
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

function signedInAs(role: Role): void {
  session.user = me(role, { currency: "USD" });
  session.loaded = true;
}

/** A product's row header: the button that expands it. */
function header(name: string): HTMLElement {
  return screen.getByRole("button", { name: new RegExp(name) });
}

beforeEach(() => {
  viewport().phone = true;
  stock.getInventory.mockResolvedValue([BLACK, WHITE]);
  catalogApi.getCatalog.mockResolvedValue({ lines: [], store_address: null });
});

afterEach(() => {
  viewport().phone = false;
  vi.resetAllMocks();
});

describe("Products on a phone", () => {
  it("shows a list instead of the table", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    expect(await screen.findByRole("list", { name: "Products" })).toBeInTheDocument();
    expect(screen.queryByRole("table")).toBeNull();
  });

  it("keeps the table wider than a phone", async () => {
    viewport().phone = false;
    signedInAs("viewer");
    render(ProductsPage);

    expect(await screen.findByRole("table")).toBeInTheDocument();
    expect(screen.queryByRole("list", { name: "Products" })).toBeNull();
  });

  it("lists every product, those with no spools too, in the table's order", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const list = await screen.findByRole("list", { name: "Products" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("Black PLA Basic");
    expect(rows[1]).toHaveTextContent("Jade White PETG");
  });

  it("shows the name, type and hex, and spool count on a collapsed row", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const list = await screen.findByRole("list", { name: "Products" });
    const [black, white] = within(list).getAllByRole("listitem");
    expect(black).toHaveTextContent("PLA · #000000");
    expect(within(black).getByLabelText("5 spools")).toHaveTextContent(/^5$/);
    expect(white).toHaveTextContent("PETG · #F5F5F0");
    expect(within(white).getByLabelText("0 spools")).toHaveTextContent(/^0$/);
  });

  it("tags only a provisional product By hand", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const list = await screen.findByRole("list", { name: "Products" });
    const [black, white] = within(list).getAllByRole("listitem");
    expect(within(white).getByText("By hand")).toBeInTheDocument();
    expect(within(black).queryByText("By hand")).toBeNull();
  });
});
