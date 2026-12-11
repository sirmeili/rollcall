import { render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { viewport } from "#lib/viewport.svelte.ts";
import { atWidth, BLACK, signedInAs, WHITE } from "../test/products-list-fixtures.ts";

const nav = vi.hoisted(() => ({ page: { url: new URL("https://localhost/products") } }));
vi.mock("$app/state", () => ({ page: nav.page }));

const stock = vi.hoisted(() => ({ getInventory: vi.fn(), updateProduct: vi.fn() }));
vi.mock("#lib/api/stock.ts", () => stock);
const catalogApi = vi.hoisted(() => ({ getCatalog: vi.fn() }));
vi.mock("#lib/api/catalog.ts", () => catalogApi);

const ProductsPage = (await import("./products/+page.svelte")).default;

/** Black PLA: Low stock, two of its three open spools nearly out. */
const LOW_BLACK = {
  ...BLACK,
  low_stock: true,
  open_spools: [
    { id: 11, remaining_pct: 10, nearly_out: true },
    { id: 12, remaining_pct: 60, nearly_out: false },
    { id: 13, remaining_pct: 5, nearly_out: true },
  ],
};

/** Black's catalog link, after the catalog dropped its color. */
const DROPPED_LINK = {
  ...BLACK.product.catalog_link!,
  uuid: null,
  name: null,
  line: null,
  hexes: null,
  in_catalog: false,
  was_line: "PLA Basic",
  was_name: "Black",
};

/** Jade White PETG: not Low stock, no open spools. */
const CALM_WHITE = { ...WHITE, low_stock: false, open_spools: [] };

beforeEach(() => {
  stock.getInventory.mockResolvedValue([LOW_BLACK, CALM_WHITE]);
  catalogApi.getCatalog.mockResolvedValue({ lines: [], store_address: null });
  signedInAs("viewer");
});

afterEach(() => {
  viewport().phone = false;
  vi.resetAllMocks();
});

/** The collapsed rows, in the list's order. */
async function rows(): Promise<HTMLElement[]> {
  const list = await screen.findByRole("list", { name: "Products" });
  return within(list).getAllByRole("listitem");
}

describe("Products' collapsed row wider than a phone", () => {
  beforeEach(() => atWidth(false));

  it("shows the catalog color's name, or that none is linked", async () => {
    render(ProductsPage);

    const [black, white] = await rows();
    expect(within(black).getByText("PLA Basic · Black")).toBeInTheDocument();
    expect(within(white).getByText("Not linked")).toBeInTheDocument();
  });

  it("says when the catalog has dropped the linked color", async () => {
    const link = BLACK.product.catalog_link!;
    stock.getInventory.mockResolvedValue([
      {
        ...LOW_BLACK,
        product: {
          ...BLACK.product,
          catalog_link: {
            ...link,
            uuid: null,
            name: null,
            line: null,
            hexes: null,
            in_catalog: false,
            was_line: "PLA Basic",
            was_name: "Black",
          },
        },
      },
    ]);
    render(ProductsPage);

    const [black] = await rows();
    expect(within(black).getByText("No longer in the catalog")).toBeInTheDocument();
  });

  it("shows a dropped catalog color as plain muted text, as Not linked looks, not a flag", async () => {
    stock.getInventory.mockResolvedValue([
      { ...LOW_BLACK, product: { ...BLACK.product, catalog_link: DROPPED_LINK } },
      CALM_WHITE,
    ]);
    render(ProductsPage);

    const [black, white] = await rows();
    const dropped = within(black).getByText("No longer in the catalog");
    expect(dropped).not.toHaveClass("badge-low");
    expect(dropped.className).toBe(within(white).getByText("Not linked").className);
  });

  it("flags a Low-stock product LOW, and only that one", async () => {
    render(ProductsPage);

    const [black, white] = await rows();
    expect(within(black).getByText("LOW")).toBeInTheDocument();
    expect(within(white).queryByText("LOW")).toBeNull();
  });

  it("counts the open spools that are nearly out", async () => {
    render(ProductsPage);

    const [black, white] = await rows();
    expect(within(black).getByText("2 nearly out")).toBeInTheDocument();
    expect(within(white).queryByText(/nearly out/)).toBeNull();
  });

  it("shows the On order count", async () => {
    render(ProductsPage);

    const [black, white] = await rows();
    expect(within(black).getByLabelText("3 on order")).toHaveTextContent(/^3$/);
    expect(within(white).getByLabelText("0 on order")).toHaveTextContent(/^0$/);
  });

  it("names the columns in a heading row above the list, hidden from assistive technology", async () => {
    render(ProductsPage);
    await rows();

    const heading = screen.getByText("Flags").parentElement!;
    expect(heading).toHaveAttribute("aria-hidden", "true");
    expect([...heading.children].map((cell) => cell.textContent)).toEqual([
      "Product",
      "Catalog color",
      "Flags",
      "Spools",
      "On order",
    ]);
    expect(screen.queryByRole("table")).toBeNull();
    expect(screen.queryByRole("columnheader")).toBeNull();
  });
});

describe("Products' collapsed row on a phone", () => {
  beforeEach(() => atWidth(true));

  it("shows the name, type and hex, By hand and the spool count, and nothing more", async () => {
    render(ProductsPage);

    const [black, white] = await rows();
    expect(black).toHaveTextContent("Black PLA Basic");
    expect(black).toHaveTextContent("PLA · #000000");
    expect(within(black).getByLabelText("5 spools")).toBeInTheDocument();
    expect(within(white).getByText("By hand")).toBeInTheDocument();
    for (const row of [black, white]) {
      expect(within(row).queryByText("PLA Basic · Black")).toBeNull();
      expect(within(row).queryByText("Not linked")).toBeNull();
      expect(within(row).queryByText("LOW")).toBeNull();
      expect(within(row).queryByText(/nearly out/)).toBeNull();
      expect(within(row).queryByLabelText(/on order/)).toBeNull();
    }
  });

  it("has no heading row", async () => {
    render(ProductsPage);
    await rows();

    expect(screen.queryByText("Flags")).toBeNull();
    expect(screen.queryByText("On order")).toBeNull();
  });
});
