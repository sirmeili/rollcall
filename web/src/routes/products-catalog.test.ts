import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Catalog, CatalogColor } from "#lib/api/catalog.ts";
import type { CatalogLink, Product, ProductSummary } from "#lib/api/types.ts";
import type { ProductChanges } from "#lib/api/stock.ts";
import { setTimeZone } from "#lib/format.ts";
import type { Role } from "#lib/roles.ts";
import { me, product, summary } from "../test/fixtures.ts";
import { atWidth, open, valueOf, WIDTHS } from "../test/products-list-fixtures.ts";

const stock = vi.hoisted(() => ({ getInventory: vi.fn(), updateProduct: vi.fn() }));
vi.mock("#lib/api/stock.ts", () => stock);
const catalogApi = vi.hoisted(() => ({ getCatalog: vi.fn() }));
vi.mock("#lib/api/catalog.ts", () => catalogApi);

const { session } = await import("#lib/auth/session.svelte.ts");
const ProductsPage = (await import("./products/+page.svelte")).default;

function link(fields: Partial<CatalogLink> = {}): CatalogLink {
  return {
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
    ...fields,
  };
}

function color(uuid: string, name: string, hex: string, code: string | null): CatalogColor {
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
      uuid: "pla-basic",
      name: "PLA Basic",
      material: "PLA",
      colors: [
        color("var-black", "Black", "000000", "10101"),
        color("var-jade", "Jade White", "FFFFFF", "10100"),
        color("var-green", "Green", "00AE42", null),
      ],
    },
    {
      uuid: "petg-hf",
      name: "PETG HF",
      material: "PETG",
      colors: [color("var-petg-black", "Black", "000000", "33102")],
    },
  ],
  synced: true,
  dataset_version: "2026.11.15",
  last_success_at: "2026-11-15T04:00:00Z",
  cutoff: 10,
  out_of_date: false,
  store_address: "https://us.store.bambulab.com",
};

const BY_TAG = summary({ product: product({ id: 1, catalog_link: link() }) });
const BY_HAND = summary({
  product: product({
    id: 2,
    display_name: "White PLA",
    color_rgba: "FFFFFFFF",
    provisional: true,
    material_id: null,
    variant_id: null,
    catalog_link: link({
      uuid: "var-jade",
      name: "Jade White",
      hexes: ["FFFFFF"],
      bambu_code: "10100",
      how: "hand",
      linked_by: "frank",
      linked_at: "2026-11-17T10:00:00Z",
      tag_link_exists: false,
    }),
  }),
});
const NOT_LINKED = summary({
  product: product({
    id: 3,
    display_name: "Teal PETG",
    filament_type: "PETG",
    color_rgba: "008080FF",
    provisional: true,
    catalog_link: null,
  }),
});
const DROPPED = summary({
  product: product({
    id: 4,
    display_name: "Glow green",
    color_rgba: "7FFF00FF",
    catalog_link: link({
      uuid: null,
      name: null,
      line: null,
      hexes: null,
      bambu_code: null,
      how: "hand",
      in_catalog: false,
      linked_by: "frank",
      linked_at: "2026-03-02T10:00:00Z",
      was_line: "PLA Glow",
      was_name: "Green",
    }),
  }),
});

function signedInAs(role: Role): void {
  session.user = me(role);
  session.loaded = true;
}

/** The catalog color in a product's expanded row, expanding it first unless it already is. */
async function cell(name: string) {
  return within(valueOf(await open(name), "Catalog color"));
}

/** The server: a product update applies the changes, a catalog color linking the product by
 * hand, and later inventory reads see them. */
function saveLikeTheServer(): void {
  stock.updateProduct.mockImplementation(async (id: number, changes: ProductChanges) => {
    const items: ProductSummary[] = await stock.getInventory();
    const { catalog_color: pick, ...fields } = changes;
    const before = items.find((item) => item.product.id === id)!.product;
    const next: Product = { ...before, ...fields };
    if (pick === null) next.catalog_link = null;
    if (typeof pick === "string") {
      const line = CATALOG.lines.find((l) => l.colors.some((c) => c.uuid === pick))!;
      const picked = line.colors.find((c) => c.uuid === pick)!;
      next.catalog_link = link({
        uuid: pick,
        name: picked.name,
        line: line.name,
        hexes: picked.hexes,
        bambu_code: picked.bambu_code,
        how: "hand",
        linked_by: "frank",
        linked_at: "2026-11-17T15:00:00Z",
        tag_link_exists: false,
      });
    }
    stock.getInventory.mockResolvedValue(
      items.map((item) => (item.product.id === id ? { ...item, product: next } : item)),
    );
    return next;
  });
}

/** Makes a row invalid, with a default price that is not an amount, so its changes wait. */
async function block(name: string): Promise<void> {
  await open(name);
  await userEvent.type(screen.getByLabelText(`Default price ($) for ${name}`), "abc");
}

/** Fixes the blocked row's default price and leaves the field, which saves the row. */
async function unblock(name: string): Promise<void> {
  const price = screen.getByLabelText(`Default price ($) for ${name}`);
  await userEvent.clear(price);
  await userEvent.type(price, "20");
  await userEvent.tab();
}

/** Opens the Catalog color dialog from a product's expanded row. */
async function openDialog(name: string) {
  const detail = await open(name);
  await userEvent.click(
    within(detail).getByRole("button", { name: new RegExp(`^Catalog color for ${name}:`) }),
  );
  return within(await screen.findByRole("dialog", { name: "Catalog color" }));
}

beforeEach(() => {
  vi.useFakeTimers({ now: new Date("2026-11-17T15:00:00Z"), shouldAdvanceTime: true });
  setTimeZone("UTC");
  signedInAs("editor");
  stock.getInventory.mockResolvedValue([BY_TAG, BY_HAND, NOT_LINKED, DROPPED]);
  catalogApi.getCatalog.mockResolvedValue(CATALOG);
  saveLikeTheServer();
});

afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
  setTimeZone(undefined);
  atWidth(false);
});

describe("Products page, the expanded row's catalog color", () => {
  it("shows each product's catalog color and how it was linked, after its source", async () => {
    render(ProductsPage);

    const terms = [...(await open("White PLA")).querySelectorAll("dt")].map((dt) => dt.textContent);
    expect(terms.slice(-3)).toEqual(["On order", "Source", "Catalog color"]);
    expect((await cell("Black PLA Basic")).getByText("PLA Basic · Black")).toBeInTheDocument();
    expect((await cell("Black PLA Basic")).getByText("From its tag")).toBeInTheDocument();
    expect((await cell("White PLA")).getByText("PLA Basic · Jade White")).toBeInTheDocument();
    expect((await cell("White PLA")).getByText("Linked by hand")).toBeInTheDocument();
    expect((await cell("Teal PETG")).getByText("Not linked")).toBeInTheDocument();
    expect((await cell("Glow green")).getByText("No longer in the catalog")).toBeInTheDocument();
  });

  it('shows "From the catalog" for a product made from a catalog color', async () => {
    const fromCatalog = summary({
      product: product({ ...BY_HAND.product, id: 5, display_name: "Jade White PLA Basic" }),
    });
    fromCatalog.product.from_catalog = true;
    stock.getInventory.mockResolvedValue([BY_HAND, fromCatalog]);
    render(ProductsPage);

    expect(valueOf(await open("Jade White PLA Basic"), "Source")).toHaveTextContent(
      /^From the catalog$/,
    );
    expect(valueOf(await open("White PLA"), "Source")).toHaveTextContent(/^Added by hand$/);
  });

  it.each(WIDTHS)(
    "shows Viewers the catalog color without a way to change it $width",
    async ({ phone }) => {
      atWidth(phone);
      signedInAs("viewer");
      render(ProductsPage);

      expect((await cell("White PLA")).getByText("PLA Basic · Jade White")).toBeInTheDocument();
      expect((await cell("Teal PETG")).getByText("Not linked")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: /^Catalog color for/ })).toBeNull();
    },
  );

  it("names each catalog color's link for screen readers", async () => {
    render(ProductsPage);

    await open("White PLA");
    expect(
      screen.getByRole("button", {
        name: "Catalog color for White PLA: PLA Basic · Jade White, linked by hand. Change",
      }),
    ).toHaveAttribute("aria-haspopup", "dialog");
    await open("Teal PETG");
    expect(
      screen.getByRole("button", { name: "Catalog color for Teal PETG: not linked. Change" }),
    ).toBeInTheDocument();
  });
});

describe("Products page, Catalog color dialog", () => {
  it("shows a manual link, who made it and when, with Clear and Find in store", async () => {
    render(ProductsPage);

    const dialog = await openDialog("White PLA");

    const current = within(dialog.getByRole("group", { name: "Current link" }));
    expect(current.getByText("PLA Basic · Jade White")).toBeInTheDocument();
    expect(current.getByText("10100")).toBeInTheDocument();
    expect(current.getByText("Linked by hand by frank, 17 Nov 2026")).toBeInTheDocument();
    expect(dialog.getByRole("button", { name: "Clear" })).toBeEnabled();
    expect(
      dialog.getByText("This product has no tag, so clearing leaves it not linked."),
    ).toBeInTheDocument();
    const store = dialog.getByRole("link", { name: "Find in store (opens in a new tab)" });
    expect(store).toHaveAttribute("href", "https://us.store.bambulab.com/search?q=10100");
    expect(store).toHaveAttribute("target", "_blank");
  });

  it("offers no Clear for a link from the tag", async () => {
    render(ProductsPage);

    const dialog = await openDialog("Black PLA Basic");

    expect(dialog.getByText("From its tag")).toBeInTheDocument();
    expect(dialog.getByRole("button", { name: "Clear" })).toBeDisabled();
    expect(dialog.getByText("Clearing goes back to the color from its tag.")).toBeInTheDocument();
  });

  it("explains a link to a color the catalog has dropped", async () => {
    render(ProductsPage);

    const dialog = await openDialog("Glow green");

    expect(dialog.getByText("No longer in the catalog")).toBeInTheDocument();
    expect(
      dialog.getByText(
        "Was PLA Glow · Green, linked by hand by frank, 2 Mar 2026. Pick a new color or clear it.",
      ),
    ).toBeInTheDocument();
    expect(dialog.queryByRole("link", { name: /Find in store/ })).toBeNull();
  });

  it("lists the product's material first and searches name, line and Bambu code", async () => {
    render(ProductsPage);

    const dialog = await openDialog("Teal PETG");

    expect(await dialog.findByText("PETG colors")).toBeInTheDocument();
    expect(dialog.getAllByRole("button", { name: /Bambu code|no Bambu code/ })).toHaveLength(1);
    const search = dialog.getByRole("searchbox", { name: "Link to a catalog color" });
    await userEvent.type(search, "green");
    expect(dialog.getByText("1 match")).toBeInTheDocument();
    expect(
      dialog.getByRole("button", { name: "Green, PLA Basic, no Bambu code" }),
    ).toBeInTheDocument();
    await userEvent.clear(search);
    await userEvent.type(search, "33102");
    expect(
      dialog.getByRole("button", { name: "Black, PETG HF, Bambu code 33102" }),
    ).toBeInTheDocument();
    await userEvent.clear(search);
    await userEvent.type(search, "pla basic");
    expect(dialog.getByText("3 matches")).toBeInTheDocument();
    await userEvent.clear(search);
    await userEvent.type(search, "mauve");
    expect(dialog.getByText('No catalog colors match "mauve".')).toBeInTheDocument();
  });

  it.each(WIDTHS)(
    "saves a picked color as soon as the dialog's Save is pressed $width",
    async ({ phone }) => {
      atWidth(phone);
      render(ProductsPage);

      const dialog = await openDialog("Teal PETG");
      await userEvent.click(await dialog.findByRole("button", { name: /^Black, PETG HF/ }));
      expect(dialog.getByText("Linked by hand by frank when you save")).toBeInTheDocument();
      expect(dialog.getByText("Not saved yet")).toBeInTheDocument();
      expect(stock.updateProduct).not.toHaveBeenCalled();
      await userEvent.click(dialog.getByRole("button", { name: "Save" }));

      expect(screen.queryByRole("dialog")).toBeNull();
      expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(3, {
        catalog_color: "var-petg-black",
      });
      const row = screen.getByDisplayValue("Teal PETG").closest("li")!;
      expect(await within(row).findByText("Saved")).toBeInTheDocument();
      expect((await cell("Teal PETG")).getByText("PETG HF · Black")).toBeInTheDocument();
      expect((await cell("Teal PETG")).queryByText("Not saved yet")).toBeNull();
    },
  );

  it("waits to save a pick while another field on its row is invalid", async () => {
    render(ProductsPage);

    await block("Teal PETG");
    const dialog = await openDialog("Teal PETG");
    await userEvent.click(await dialog.findByRole("button", { name: /^Black, PETG HF/ }));
    await userEvent.click(dialog.getByRole("button", { name: "Save" }));

    expect(stock.updateProduct).not.toHaveBeenCalled();
    expect((await cell("Teal PETG")).getByText("PETG HF · Black")).toBeInTheDocument();
    expect((await cell("Teal PETG")).getByText("Not saved yet")).toBeInTheDocument();
    const row = screen.getByDisplayValue("Teal PETG").closest("li")!;
    expect(within(row).getByRole("status")).toHaveTextContent(
      "Default price: an amount like 24.99.",
    );

    await unblock("Teal PETG");
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(3, {
      default_price_minor: 2000,
      catalog_color: "var-petg-black",
    });
  });

  it("shows a refused pick's error on its row", async () => {
    stock.updateProduct.mockRejectedValueOnce(new Error("down"));
    render(ProductsPage);

    const dialog = await openDialog("Teal PETG");
    await userEvent.click(await dialog.findByRole("button", { name: /^Black, PETG HF/ }));
    await userEvent.click(dialog.getByRole("button", { name: "Save" }));

    const row = screen.getByDisplayValue("Teal PETG").closest("li")!;
    expect(await within(row).findByText(/^Not saved\./)).toBeInTheDocument();
    expect((await cell("Teal PETG")).getByText("Not saved yet")).toBeInTheDocument();
  });

  it.each(WIDTHS)("clears a manual link back to none $width", async ({ phone }) => {
    atWidth(phone);
    render(ProductsPage);

    const dialog = await openDialog("White PLA");
    await userEvent.click(dialog.getByRole("button", { name: "Clear" }));
    expect(dialog.getByText("Not linked")).toBeInTheDocument();
    await userEvent.click(dialog.getByRole("button", { name: "Save" }));

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(2, { catalog_color: null });
  });

  it("drops what was picked on Cancel or Escape", async () => {
    render(ProductsPage);

    let dialog = await openDialog("Teal PETG");
    await userEvent.click(await dialog.findByRole("button", { name: /^Black, PETG HF/ }));
    await userEvent.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();

    dialog = await openDialog("Teal PETG");
    await userEvent.click(await dialog.findByRole("button", { name: /^Black, PETG HF/ }));
    await userEvent.keyboard("{Escape}");

    expect(screen.queryByRole("dialog")).toBeNull();
    expect((await cell("Teal PETG")).getByText("Not linked")).toBeInTheDocument();
    expect(stock.updateProduct).not.toHaveBeenCalled();
  });

  it("keeps Save off until something new is picked", async () => {
    render(ProductsPage);

    const dialog = await openDialog("White PLA");
    expect(dialog.getByRole("button", { name: "Save" })).toBeDisabled();
    await userEvent.click(
      await dialog.findByRole("button", { name: "Jade White, PLA Basic, Bambu code 10100" }),
    );

    expect(dialog.getByRole("button", { name: "Save" })).toBeDisabled();
  });

  it("says why the catalog could not be read", async () => {
    catalogApi.getCatalog.mockRejectedValue(new Error("down"));
    render(ProductsPage);

    const dialog = await openDialog("Teal PETG");

    expect(await dialog.findByRole("alert")).toBeInTheDocument();
  });
});

describe("Products page, staging the catalog name", () => {
  /** A product from the AMS with its default name, not linked. */
  const DEFAULT_NAMED = summary({
    product: product({
      id: 5,
      display_name: "PETG HF #008080",
      filament_type: "PETG",
      color_rgba: "008080FF",
      provisional: true,
      from_ams: true,
      catalog_link: null,
    }),
  });

  /** A product with its default name, linked by hand to a color the catalog has dropped. */
  const DROPPED_DEFAULT = summary({
    product: product({ ...DROPPED.product, display_name: "PLA #7FFF00" }),
  });

  /** Picks a color in the product's Catalog color dialog and stages it. */
  async function pick(name: string, color: RegExp): Promise<void> {
    const dialog = await openDialog(name);
    await userEvent.click(await dialog.findByRole("button", { name: color }));
    await userEvent.click(dialog.getByRole("button", { name: "Save" }));
  }

  it("shows the catalog name for a product with its default name, saved with the link", async () => {
    stock.getInventory.mockResolvedValue([DEFAULT_NAMED]);
    render(ProductsPage);

    await pick("PETG HF #008080", /^Black, PETG HF/);

    expect(screen.getByDisplayValue("Black PETG HF")).toBeInTheDocument();
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(5, {
      display_name: "Black PETG HF",
      catalog_color: "var-petg-black",
    });
  });

  it("saves the staged name as edited", async () => {
    stock.getInventory.mockResolvedValue([DEFAULT_NAMED]);
    render(ProductsPage);

    await block("PETG HF #008080");
    await pick("PETG HF #008080", /^Black, PETG HF/);
    await userEvent.type(screen.getByDisplayValue("Black PETG HF"), " spare");
    await unblock("PETG HF #008080");

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(5, {
      display_name: "Black PETG HF spare",
      default_price_minor: 2000,
      catalog_color: "var-petg-black",
    });
  });

  it("stages only the link for a product whose name was typed", async () => {
    render(ProductsPage);

    await pick("Teal PETG", /^Black, PETG HF/);

    expect(screen.getByDisplayValue("Teal PETG")).toBeInTheDocument();
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(3, {
      catalog_color: "var-petg-black",
    });
  });

  it("drops a waiting pick with the name it set when Escape puts the name back", async () => {
    stock.getInventory.mockResolvedValue([DEFAULT_NAMED]);
    render(ProductsPage);

    await block("PETG HF #008080");
    await pick("PETG HF #008080", /^Black, PETG HF/);
    await userEvent.type(screen.getByDisplayValue("Black PETG HF"), "{Escape}");

    expect(screen.getByDisplayValue("PETG HF #008080")).toBeInTheDocument();
    expect((await cell("PETG HF #008080")).getByText("Not linked")).toBeInTheDocument();
    await unblock("PETG HF #008080");
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(5, { default_price_minor: 2000 });
  });

  it("keeps a waiting pick when Escape puts back another field", async () => {
    stock.getInventory.mockResolvedValue([DEFAULT_NAMED]);
    render(ProductsPage);

    await block("PETG HF #008080");
    await pick("PETG HF #008080", /^Black, PETG HF/);
    await userEvent.type(
      screen.getByLabelText("Default price ($) for PETG HF #008080"),
      "{Escape}",
    );
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(5, {
      display_name: "Black PETG HF",
      catalog_color: "var-petg-black",
    });
  });

  it("keeps a name typed in the row before the color was picked", async () => {
    stock.getInventory.mockResolvedValue([DEFAULT_NAMED]);
    render(ProductsPage);

    await block("PETG HF #008080");
    const name = screen.getByDisplayValue("PETG HF #008080");
    await userEvent.clear(name);
    await userEvent.type(name, "Spare teal");
    await pick("PETG HF #008080", /^Black, PETG HF/);

    expect(screen.getByDisplayValue("Spare teal")).toBeInTheDocument();
    await unblock("PETG HF #008080");
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(5, {
      display_name: "Spare teal",
      default_price_minor: 2000,
      catalog_color: "var-petg-black",
    });
  });

  it("stages only the link for a product that already has one", async () => {
    const linked = summary({
      product: product({ ...BY_TAG.product, display_name: "PLA Basic #000000" }),
    });
    stock.getInventory.mockResolvedValue([linked]);
    render(ProductsPage);

    await pick("PLA Basic #000000", /^Jade White, PLA Basic/);

    expect(screen.getByDisplayValue("PLA Basic #000000")).toBeInTheDocument();
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(1, { catalog_color: "var-jade" });
  });

  it("stages the catalog name over a link to a color no longer in the catalog", async () => {
    const dropped = summary({
      product: product({ ...DROPPED.product, display_name: "PLA #7FFF00" }),
    });
    stock.getInventory.mockResolvedValue([dropped]);
    render(ProductsPage);

    await pick("PLA #7FFF00", /^Green, PLA Basic/);

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(4, {
      display_name: "Green PLA Basic",
      catalog_color: "var-green",
    });
  });

  it("follows a second pick with the staged name", async () => {
    stock.getInventory.mockResolvedValue([DROPPED_DEFAULT]);
    render(ProductsPage);

    await block("PLA #7FFF00");
    await pick("PLA #7FFF00", /^Green, PLA Basic/);
    await pick("PLA #7FFF00", /^Black, PLA Basic/);

    expect(screen.getByDisplayValue("Black PLA Basic")).toBeInTheDocument();
    await unblock("PLA #7FFF00");
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(4, {
      display_name: "Black PLA Basic",
      default_price_minor: 2000,
      catalog_color: "var-black",
    });
  });

  it("puts the saved name back when a staged pick is cleared", async () => {
    stock.getInventory.mockResolvedValue([DROPPED_DEFAULT]);
    render(ProductsPage);

    await block("PLA #7FFF00");
    await pick("PLA #7FFF00", /^Green, PLA Basic/);
    const dialog = await openDialog("PLA #7FFF00");
    await userEvent.click(dialog.getByRole("button", { name: "Clear" }));
    await userEvent.click(dialog.getByRole("button", { name: "Save" }));

    expect(screen.getByDisplayValue("PLA #7FFF00")).toBeInTheDocument();
    await unblock("PLA #7FFF00");
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(4, {
      default_price_minor: 2000,
      catalog_color: null,
    });
  });

  it("keeps a staged name edited in the row when another color is picked", async () => {
    stock.getInventory.mockResolvedValue([DROPPED_DEFAULT]);
    render(ProductsPage);

    await block("PLA #7FFF00");
    await pick("PLA #7FFF00", /^Green, PLA Basic/);
    await userEvent.type(screen.getByDisplayValue("Green PLA Basic"), " spare");
    await pick("PLA #7FFF00", /^Black, PLA Basic/);

    expect(screen.getByDisplayValue("Green PLA Basic spare")).toBeInTheDocument();
    await unblock("PLA #7FFF00");
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(4, {
      display_name: "Green PLA Basic spare",
      default_price_minor: 2000,
      catalog_color: "var-black",
    });
  });

  it("sends no name when a manual link is cleared", async () => {
    const dropped = summary({
      product: product({ ...DROPPED.product, display_name: "PLA #7FFF00" }),
    });
    stock.getInventory.mockResolvedValue([dropped]);
    render(ProductsPage);

    const dialog = await openDialog("PLA #7FFF00");
    await userEvent.click(dialog.getByRole("button", { name: "Clear" }));
    await userEvent.click(dialog.getByRole("button", { name: "Save" }));

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(4, { catalog_color: null });
  });
});
