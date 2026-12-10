import { fireEvent, render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Role } from "#lib/roles.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me, product, summary } from "../test/fixtures.ts";

const nav = vi.hoisted(() => ({ page: { url: new URL("https://localhost/products") } }));
vi.mock("$app/state", () => ({ page: nav.page }));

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
  return screen.getByRole("button", { name: new RegExp(`^${name}`) });
}

/** The expanded detail of a product's row, after tapping its header. */
async function expand(name: string): Promise<HTMLElement> {
  await screen.findByRole("list", { name: "Products" });
  await userEvent.click(header(name));
  return detailOf(name);
}

/** The expanded detail of a product's row. */
function detailOf(name: string): HTMLElement {
  const id = header(name).getAttribute("aria-controls");
  return document.getElementById(id!)!;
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

  it("counts a single spool as one spool", async () => {
    stock.getInventory.mockResolvedValue([
      { ...BLACK, counts: { sealed: 0, open: 0, empty: 0, unknown: 1 } },
    ]);
    signedInAs("viewer");
    render(ProductsPage);

    const list = await screen.findByRole("list", { name: "Products" });
    expect(within(list).getByLabelText("1 spool")).toHaveTextContent(/^1$/);
  });

  it("tags only a provisional product By hand", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const list = await screen.findByRole("list", { name: "Products" });
    const [black, white] = within(list).getAllByRole("listitem");
    expect(within(white).getByText("By hand")).toBeInTheDocument();
    expect(within(black).queryByText("By hand")).toBeNull();
  });

  it("expands a row on tap, one at a time, and collapses it on a second tap", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    await screen.findByRole("list", { name: "Products" });
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "false");
    expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("link", { name: "View spools" })).toBeNull();

    await userEvent.click(header("Black PLA Basic"));
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "true");
    expect(screen.getAllByRole("link", { name: "View spools" })).toHaveLength(1);

    await userEvent.click(header("Jade White PETG"));
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "false");
    expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "true");
    expect(screen.getAllByRole("link", { name: "View spools" })).toHaveLength(1);

    await userEvent.click(header("Jade White PETG"));
    expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("link", { name: "View spools" })).toBeNull();
  });

  /** The value shown for a term in an expanded row. */
  function valueOf(detail: HTMLElement, term: string): HTMLElement {
    const dt = within(detail).getByText(term, { selector: "dt" });
    return dt.nextElementSibling as HTMLElement;
  }

  it("shows every value read-only in the expanded row", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    expect(valueOf(detail, "Display name")).toHaveTextContent("Black PLA Basic");
    expect(valueOf(detail, "Low-stock threshold")).toHaveTextContent(/^2$/);
    expect(valueOf(detail, "Nearly-out %")).toHaveTextContent(/^15%$/);
    expect(valueOf(detail, "Almost-gone %")).toHaveTextContent(/^5%$/);
    expect(valueOf(detail, "Default price ($)")).toHaveTextContent(/^\$19\.99$/);
    expect(valueOf(detail, "On order")).toHaveTextContent(/^3$/);
    expect(valueOf(detail, "Source")).toHaveTextContent(/^From tag$/);
    expect(valueOf(detail, "Catalog color")).toHaveTextContent("PLA Basic · Black");
    expect(within(detail).queryByRole("textbox")).toBeNull();
    expect(within(detail).queryByRole("spinbutton")).toBeNull();
  });

  it('shows "off", "—" and the hand source for a product without those values', async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const detail = await expand("Jade White PETG");
    expect(valueOf(detail, "Low-stock threshold")).toHaveTextContent(/^off$/);
    expect(valueOf(detail, "Nearly-out %")).toHaveTextContent(/^20%$/);
    expect(valueOf(detail, "Almost-gone %")).toHaveTextContent(/^off$/);
    expect(valueOf(detail, "Default price ($)")).toHaveTextContent(/^—$/);
    expect(valueOf(detail, "On order")).toHaveTextContent(/^—$/);
    expect(valueOf(detail, "Source")).toHaveTextContent(/^Added by hand$/);
    expect(valueOf(detail, "Catalog color")).toHaveTextContent("Not linked");
  });

  it("shows the catalog color without its link control to a Viewer", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    expect(within(detail).queryByRole("button")).toBeNull();
  });

  it("opens the Catalog color dialog from the expanded row for an Editor", async () => {
    signedInAs("editor");
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    await userEvent.click(
      within(detail).getByRole("button", { name: /^Catalog color for Black PLA Basic:/ }),
    );
    expect(await screen.findByRole("dialog", { name: "Catalog color" })).toBeInTheDocument();
  });

  it("links View spools to Spools searched for the product's name", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    expect(within(detail).getByRole("link", { name: "View spools" })).toHaveAttribute(
      "href",
      "/spools?q=Black+PLA+Basic",
    );
  });
});

describe("Products opened at a product, from Inventory's Edit product", () => {
  /** The text of each element scrolled into view. */
  const scrolled: string[] = [];

  beforeEach(() => {
    Element.prototype.scrollIntoView = function (this: Element) {
      scrolled.push(this.textContent ?? "");
    };
  });

  afterEach(() => {
    nav.page.url = new URL("https://localhost/products");
    scrolled.length = 0;
  });

  it("expands that product's row and scrolls it into view", async () => {
    nav.page.url = new URL("https://localhost/products?product=2");
    signedInAs("viewer");
    render(ProductsPage);

    await screen.findByRole("list", { name: "Products" });
    await vi.waitFor(() =>
      expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "true"),
    );
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "false");
    await vi.waitFor(() => expect(scrolled).toHaveLength(1));
    expect(scrolled[0]).toContain("Jade White PETG");
    expect(scrolled[0]).not.toContain("Black PLA Basic");
  });

  it("shows the normal list, nothing expanded, for an id that matches no product", async () => {
    nav.page.url = new URL("https://localhost/products?product=99");
    signedInAs("viewer");
    render(ProductsPage);

    await screen.findByRole("list", { name: "Products" });
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "false");
    expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "false");
    expect(scrolled).toHaveLength(0);
  });

  it("ignores the product wider than a phone", async () => {
    viewport().phone = false;
    nav.page.url = new URL("https://localhost/products?product=2");
    signedInAs("viewer");
    render(ProductsPage);

    expect(await screen.findByRole("table")).toBeInTheDocument();
    expect(scrolled).toHaveLength(0);

    // Narrowed to a phone afterwards, the list opens with nothing expanded.
    viewport().phone = true;
    await screen.findByRole("list", { name: "Products" });
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "false");
    expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "false");
  });
});

describe("Products page messages on a phone", () => {
  it("says it is loading", () => {
    stock.getInventory.mockReturnValue(new Promise(() => {}));
    signedInAs("viewer");
    render(ProductsPage);

    expect(screen.getByText("Loading…")).toBeInTheDocument();
  });

  it("says when there are no products", async () => {
    stock.getInventory.mockResolvedValue([]);
    signedInAs("viewer");
    render(ProductsPage);

    expect(
      await screen.findByText("No products yet. Scan a spool's tag to add its product."),
    ).toBeInTheDocument();
    expect(screen.queryByRole("list", { name: "Products" })).toBeNull();
  });

  it("says when the products could not be read", async () => {
    stock.getInventory.mockRejectedValue(new Error("Server down"));
    signedInAs("viewer");
    render(ProductsPage);

    expect(await screen.findByRole("alert")).toHaveTextContent("Something went wrong. Try again.");
    expect(screen.queryByRole("list", { name: "Products" })).toBeNull();
  });
});

describe("Editing a product on a phone", () => {
  beforeEach(() => {
    signedInAs("editor");
    stock.updateProduct.mockImplementation(async (id: number, changes: object) => ({
      ...[BLACK, WHITE].find((item) => item.product.id === id)!.product,
      ...changes,
    }));
  });

  /** An input of the expanded row, by its accessible name. */
  function field(detail: HTMLElement, name: string): HTMLElement {
    return within(detail).getByRole(
      /Display name|Default price/.test(name) ? "textbox" : "spinbutton",
      {
        name,
      },
    );
  }

  it("shows the five inputs in order, each with its hint and keyboard", async () => {
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const name = field(detail, "Display name for #000000");
    const low = field(detail, "Low-stock threshold for Black PLA Basic");
    const nearly = field(detail, "Nearly-out % for Black PLA Basic");
    const almost = field(detail, "Almost-gone % for Black PLA Basic");
    const price = field(detail, "Default price ($) for Black PLA Basic");
    expect([...detail.querySelectorAll("input")]).toEqual([name, low, nearly, almost, price]);

    expect(name).toHaveValue("Black PLA Basic");
    expect(low).toHaveValue(2);
    expect(nearly).toHaveValue(15);
    expect(almost).toHaveValue(5);
    expect(price).toHaveValue("19.99");

    expect(name).toHaveAccessibleDescription("Up to 100 characters.");
    expect(low).toHaveAccessibleDescription("Sealed spools. 0 turns the low-stock alert off.");
    expect(nearly).toHaveAccessibleDescription(
      "An open spool at or below this AMS % is marked nearly out.",
    );
    expect(almost).toHaveAccessibleDescription(
      "A lower AMS %, for when a spool is about to run out. 0 turns it off.",
    );
    expect(price).toHaveAccessibleDescription(
      "What a spool of it costs, for its spools without a price of their own. Empty for none.",
    );

    for (const input of [low, nearly, almost]) {
      expect(input).toHaveAttribute("inputmode", "numeric");
    }
    expect(price).toHaveAttribute("inputmode", "decimal");
  });

  it("labels each input with the words that start its accessible name", async () => {
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const labels = [...detail.querySelectorAll("label")].map((label) => label.textContent?.trim());
    expect(labels).toEqual([
      "Display name",
      "Low-stock threshold",
      "Nearly-out %",
      "Almost-gone %",
      "Default price ($)",
    ]);
    expect(within(detail).getByText("Low-stock threshold", { selector: "label" })).toHaveAttribute(
      "for",
      field(detail, "Low-stock threshold for Black PLA Basic").id,
    );
    expect(within(detail).getByText("Nearly-out %", { selector: "label" })).toHaveAttribute(
      "for",
      field(detail, "Nearly-out % for Black PLA Basic").id,
    );
    expect(within(detail).getByText("Almost-gone %", { selector: "label" })).toHaveAttribute(
      "for",
      field(detail, "Almost-gone % for Black PLA Basic").id,
    );
  });

  it("saves a field when it is left, through the product update", async () => {
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const nearly = field(detail, "Nearly-out % for Black PLA Basic");
    await userEvent.clear(nearly);
    await userEvent.type(nearly, "25");
    expect(stock.updateProduct).not.toHaveBeenCalled();
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(1, { nearly_out_pct: 25 });
    expect(await within(detail).findByRole("status")).toHaveTextContent("Saved");
  });

  it("saves the focused field when its row is collapsed", async () => {
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const name = field(detail, "Display name for #000000");
    await userEvent.type(name, " HF");
    // A tap that doesn't move focus to the header, as in Safari on iOS.
    fireEvent.click(header("Black PLA Basic"));

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(1, {
      display_name: "Black PLA Basic HF",
    });
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "false");
  });

  it("saves the focused field when another row is expanded", async () => {
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const price = field(detail, "Default price ($) for Black PLA Basic");
    await userEvent.clear(price);
    await userEvent.type(price, "21.50");
    fireEvent.click(header("Jade White PETG"));

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(1, { default_price_minor: 2150 });
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "false");
    expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "true");
  });

  it("keeps a row with an invalid value expanded, with its error, and opens no other", async () => {
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const low = field(detail, "Low-stock threshold for Black PLA Basic");
    await userEvent.clear(low);
    await userEvent.type(low, "2000");
    await userEvent.click(header("Jade White PETG"));

    expect(stock.updateProduct).not.toHaveBeenCalled();
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "true");
    expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "false");
    expect(low).toHaveValue(2000);
    expect(low).toHaveAttribute("aria-invalid", "true");
    expect(within(detail).getByRole("status")).toHaveTextContent(
      "Low at: a whole number, 0 to 1000.",
    );

    await userEvent.click(header("Black PLA Basic"));
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "true");
  });

  it("keeps a row with an invalid value listed, with its error, when the search leaves it out", async () => {
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const low = field(detail, "Low-stock threshold for Black PLA Basic");
    await userEvent.clear(low);
    await userEvent.type(low, "2000");
    await userEvent.type(screen.getByRole("searchbox", { name: "Search name or color" }), "jade");

    const rows = within(screen.getByRole("list", { name: "Products" })).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("Black PLA Basic");
    expect(rows[1]).toHaveTextContent("Jade White PETG");
    expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "true");
    expect(within(detailOf("Black PLA Basic")).getByRole("status")).toHaveTextContent(
      "Low at: a whole number, 0 to 1000.",
    );
  });

  it("leaves out a valid expanded row that the search does not match", async () => {
    render(ProductsPage);

    await expand("Black PLA Basic");
    await userEvent.type(screen.getByRole("searchbox", { name: "Search name or color" }), "jade");

    const rows = within(screen.getByRole("list", { name: "Products" })).getAllByRole("listitem");
    expect(rows).toHaveLength(1);
    expect(rows[0]).toHaveTextContent("Jade White PETG");
  });

  it("has no Save changes button and no help paragraph under the list", async () => {
    render(ProductsPage);

    await expand("Black PLA Basic");
    expect(screen.queryByRole("button", { name: /Save changes/ })).toBeNull();
    expect(screen.queryByText(/0 turns the low-stock alert off\. Nearly out:/)).toBeNull();
  });
});
