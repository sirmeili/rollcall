import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Catalog, CatalogColor } from "#lib/api/catalog.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { product, summary } from "../test/fixtures.ts";
import { header, signedInAs } from "../test/products-phone-fixtures.ts";

const nav = vi.hoisted(() => ({ page: { url: new URL("https://localhost/products") } }));
vi.mock("$app/state", () => ({ page: nav.page }));

const stock = vi.hoisted(() => ({ getInventory: vi.fn(), updateProduct: vi.fn() }));
vi.mock("#lib/api/stock.ts", () => stock);
const catalogApi = vi.hoisted(() => ({ getCatalog: vi.fn() }));
vi.mock("#lib/api/catalog.ts", () => catalogApi);

const ProductsPage = (await import("./products/+page.svelte")).default;

function color(uuid: string, name: string, hex: string, code: string): CatalogColor {
  return {
    uuid,
    name,
    hexes: [hex],
    discontinued: false,
    multi_color: false,
    gradient: false,
    bambu_code: code,
    similar: [],
    owned: false,
    owned_products: [],
    linked_none_in_stock: [],
    on_order: 0,
  };
}

const CATALOG: Catalog = {
  lines: [
    {
      uuid: "petg-hf",
      name: "PETG HF",
      material: "PETG",
      colors: [color("var-petg-white", "White", "FFFFFF", "33100")],
    },
  ],
  synced: true,
  dataset_version: "2026.11.15",
  last_success_at: "2026-11-15T04:00:00Z",
  cutoff: 10,
  out_of_date: false,
  store_address: "https://us.store.bambulab.com",
};

/** A product named after its catalog color would be, linked by hand, so Clear is offered. */
const TEAL = summary({
  product: product({
    id: 3,
    display_name: "Teal PETG",
    filament_type: "PETG",
    color_rgba: "008080FF",
    provisional: true,
    catalog_link: {
      uuid: "var-petg-white",
      name: "White",
      line: "PETG HF",
      hexes: ["FFFFFF"],
      bambu_code: "33100",
      how: "hand",
      in_catalog: true,
      linked_by: "frank",
      linked_at: "2026-11-17T10:00:00Z",
      was_line: null,
      was_name: null,
      tag_link_exists: false,
    },
  }),
});
const UNLINKED = summary({
  product: product({
    id: 4,
    display_name: "Mint PETG",
    filament_type: "PETG",
    color_rgba: "98FF98FF",
    provisional: true,
    catalog_link: null,
  }),
});

/** Expands a product's row and returns its Catalog color control. */
async function catalogControl(name: string): Promise<HTMLElement> {
  await screen.findByRole("list", { name: "Products" });
  await userEvent.click(header(name));
  return screen.getByRole("button", { name: new RegExp(`^Catalog color for ${name}:`) });
}

beforeEach(() => {
  viewport().phone = true;
  signedInAs("editor");
  stock.getInventory.mockResolvedValue([TEAL, UNLINKED]);
  stock.updateProduct.mockImplementation(async (id: number, changes: object) => ({
    ...[TEAL, UNLINKED].find((item) => item.product.id === id)!.product,
    ...changes,
  }));
  catalogApi.getCatalog.mockResolvedValue(CATALOG);
});

afterEach(() => {
  viewport().phone = false;
  vi.resetAllMocks();
});

describe("The Catalog color dialog on a phone", () => {
  it("opens from the expanded row as a full-height sheet", async () => {
    render(ProductsPage);

    await userEvent.click(await catalogControl("Mint PETG"));

    expect(await screen.findByRole("dialog", { name: "Catalog color" })).toHaveClass("sheet");
  });

  it("opens as a centred dialog wider than a phone", async () => {
    viewport().phone = false;
    render(ProductsPage);

    await userEvent.click(
      await screen.findByRole("button", { name: /^Catalog color for Mint PETG:/ }),
    );

    expect(await screen.findByRole("dialog", { name: "Catalog color" })).not.toHaveClass("sheet");
  });

  it("saves a picked color as soon as the sheet's Save is pressed", async () => {
    render(ProductsPage);

    await userEvent.click(await catalogControl("Mint PETG"));
    const sheet = within(await screen.findByRole("dialog", { name: "Catalog color" }));
    await userEvent.click(await sheet.findByRole("button", { name: /^White, PETG HF/ }));
    expect(stock.updateProduct).not.toHaveBeenCalled();
    await userEvent.click(sheet.getByRole("button", { name: "Save" }));

    expect(screen.queryByRole("dialog")).toBeNull();
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(4, {
      catalog_color: "var-petg-white",
    });
  });

  it("saves the removal of a link by hand as soon as the sheet's Save is pressed", async () => {
    render(ProductsPage);

    await userEvent.click(await catalogControl("Teal PETG"));
    const sheet = within(await screen.findByRole("dialog", { name: "Catalog color" }));
    await userEvent.click(sheet.getByRole("button", { name: "Clear" }));
    await userEvent.click(sheet.getByRole("button", { name: "Save" }));

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(3, { catalog_color: null });
  });

  it.each([
    [
      "Cancel",
      () =>
        userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Cancel" })),
    ],
    ["Escape", () => userEvent.keyboard("{Escape}")],
  ])("returns focus to its opener, the row still expanded, on %s", async (_, close) => {
    render(ProductsPage);

    const opener = await catalogControl("Mint PETG");
    await userEvent.click(opener);
    await screen.findByRole("dialog", { name: "Catalog color" });
    await close();

    expect(screen.queryByRole("dialog")).toBeNull();
    expect(stock.updateProduct).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: /^Mint PETG/ })).toHaveAttribute(
      "aria-expanded",
      "true",
    );
    expect(opener).toHaveFocus();
  });

  it("returns focus to its opener, the row still expanded, after a pick is saved", async () => {
    render(ProductsPage);

    await userEvent.click(await catalogControl("Mint PETG"));
    const sheet = within(await screen.findByRole("dialog", { name: "Catalog color" }));
    await userEvent.click(await sheet.findByRole("button", { name: /^White, PETG HF/ }));
    await userEvent.click(sheet.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Saved")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Mint PETG/ })).toHaveAttribute(
      "aria-expanded",
      "true",
    );
    expect(screen.getByRole("button", { name: /^Catalog color for Mint PETG:/ })).toHaveFocus();
  });

  it("keeps Tab and Shift+Tab inside the sheet", async () => {
    render(ProductsPage);

    await userEvent.click(await catalogControl("Mint PETG"));
    const sheet = within(await screen.findByRole("dialog", { name: "Catalog color" }));
    const search = await sheet.findByRole("searchbox");
    const cancel = sheet.getByRole("button", { name: "Cancel" });
    cancel.focus();

    await userEvent.tab();
    expect(search).toHaveFocus();

    await userEvent.tab({ shift: true });
    expect(cancel).toHaveFocus();

    await userEvent.tab();
    expect(search).toHaveFocus();

    await userEvent.tab();
    expect(search).not.toHaveFocus();
    expect(screen.getByRole("dialog", { name: "Catalog color" })).toContainElement(
      document.activeElement as HTMLElement,
    );
  });

  it("offers a Viewer no way to open it", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    await screen.findByRole("list", { name: "Products" });
    await userEvent.click(screen.getByRole("button", { name: /^Mint PETG/ }));

    expect(screen.queryByRole("button", { name: /^Catalog color for/ })).toBeNull();
    expect(screen.getByText("Not linked")).toBeInTheDocument();
  });
});
