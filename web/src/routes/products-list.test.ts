import { fireEvent, render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { viewport } from "#lib/viewport.svelte.ts";
import {
  atWidth,
  BLACK,
  detailOf,
  expand,
  header,
  signedInAs,
  valueOf,
  WHITE,
  WIDTHS,
} from "../test/products-list-fixtures.ts";

const nav = vi.hoisted(() => ({ page: { url: new URL("https://localhost/products") } }));
vi.mock("$app/state", () => ({ page: nav.page }));

const stock = vi.hoisted(() => ({ getInventory: vi.fn(), updateProduct: vi.fn() }));
vi.mock("#lib/api/stock.ts", () => stock);
const catalogApi = vi.hoisted(() => ({ getCatalog: vi.fn() }));
vi.mock("#lib/api/catalog.ts", () => catalogApi);

const ProductsPage = (await import("./products/+page.svelte")).default;

beforeEach(() => {
  stock.getInventory.mockResolvedValue([BLACK, WHITE]);
  catalogApi.getCatalog.mockResolvedValue({ lines: [], store_address: null });
});

afterEach(() => {
  viewport().phone = false;
  vi.resetAllMocks();
});

/** Asserts the elements come in this order in the page, each after the one before. */
function expectInOrder(elements: Element[]): void {
  for (const [i, element] of elements.slice(1).entries()) {
    expect(
      elements[i].compareDocumentPosition(element) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  }
}

describe.each(WIDTHS)("Products $width", ({ phone }) => {
  beforeEach(() => atWidth(phone));

  it("shows the list, and no table", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    expect(await screen.findByRole("list", { name: "Products" })).toBeInTheDocument();
    expect(screen.queryByRole("table")).toBeNull();
  });

  it("lists every product, those with no spools too, in the inventory's order", async () => {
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

  it("expands a row on a click, one at a time, and collapses it on a second click", async () => {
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

  it("orders a Viewer's expanded row: the five values, then On order, Source, catalog color and View spools", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    expectInOrder([
      valueOf(detail, "Display name"),
      valueOf(detail, "Low-stock threshold"),
      valueOf(detail, "Nearly-out %"),
      valueOf(detail, "Almost-gone %"),
      valueOf(detail, "Default price ($)"),
      valueOf(detail, "On order"),
      valueOf(detail, "Source"),
      valueOf(detail, "Catalog color"),
      within(detail).getByRole("link", { name: "View spools" }),
    ]);
  });

  it("orders an Editor's expanded row: the five fields and their status, then On order, Source, catalog color and View spools", async () => {
    signedInAs("editor");
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const inputs = [...detail.querySelectorAll("input")];
    expect(inputs).toHaveLength(5);
    expectInOrder([
      ...inputs,
      within(detail).getByRole("status"),
      valueOf(detail, "On order"),
      valueOf(detail, "Source"),
      valueOf(detail, "Catalog color"),
      within(detail).getByRole("link", { name: "View spools" }),
    ]);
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

  it.each(["viewer", "editor"] as const)(
    "links View spools to Spools searched for the product's name, for an %s",
    async (role) => {
      signedInAs(role);
      render(ProductsPage);

      const detail = await expand("Black PLA Basic");
      expect(within(detail).getByRole("link", { name: "View spools" })).toHaveAttribute(
        "href",
        "/spools?q=Black+PLA+Basic",
      );
    },
  );
});

describe.each(WIDTHS)(
  "Products opened at a product, from Inventory's Edit product, $width",
  ({ phone }) => {
    /** The text of each element scrolled into view. */
    const scrolled: string[] = [];

    beforeEach(() => {
      atWidth(phone);
      Element.prototype.scrollIntoView = function (this: Element) {
        scrolled.push(this.textContent ?? "");
      };
    });

    afterEach(() => {
      nav.page.url = new URL("https://localhost/products");
      scrolled.length = 0;
    });

    it("expands that product's row and scrolls it into view, with the search empty", async () => {
      nav.page.url = new URL("https://localhost/products?product=2");
      signedInAs("viewer");
      render(ProductsPage);

      await screen.findByRole("list", { name: "Products" });
      await vi.waitFor(() =>
        expect(header("Jade White PETG")).toHaveAttribute("aria-expanded", "true"),
      );
      expect(header("Black PLA Basic")).toHaveAttribute("aria-expanded", "false");
      expect(screen.getByRole("searchbox", { name: "Search name or color" })).toHaveValue("");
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
      expect(within(screen.getByRole("list")).getAllByRole("listitem")).toHaveLength(2);
      expect(scrolled).toHaveLength(0);
    });
  },
);

describe.each(WIDTHS)("Products page messages $width", ({ phone }) => {
  beforeEach(() => atWidth(phone));

  it.each(["viewer", "editor"] as const)(
    "has a short note under the list in place of the threshold footnote, for an %s",
    async (role) => {
      signedInAs(role);
      render(ProductsPage);

      const list = await screen.findByRole("list", { name: "Products" });
      const note = screen.getByText(/catalog color from its tag's Bambu code/);
      expect(note).toHaveTextContent(
        "A product gets its catalog color from its tag's Bambu code; link the others by hand. " +
          "A product added by hand is merged into the real one when one of its tags is scanned.",
      );
      expect(list.compareDocumentPosition(note) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      expect(screen.queryByText(/Low at: 0 turns the low-stock alert off/)).toBeNull();
      expect(screen.queryByText(/Nearly out: an open spool/)).toBeNull();
      expect(screen.queryByText(/Default price: what a spool of it costs/)).toBeNull();
    },
  );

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

describe.each(WIDTHS)("Editing a product $width", ({ phone }) => {
  beforeEach(() => {
    atWidth(phone);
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
    // A click that doesn't move focus to the header, as a tap in Safari on iOS.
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

  it.each([
    ["Display name for #000000", "", "Enter a name."],
    ["Low-stock threshold for Black PLA Basic", "1001", "Low at: a whole number, 0 to 1000."],
    ["Nearly-out % for Black PLA Basic", "101", "Nearly out: a whole number, 0 to 100."],
    [
      "Almost-gone % for Black PLA Basic",
      "15",
      "Almost gone: lower than Nearly out, or 0 for off.",
    ],
    ["Default price ($) for Black PLA Basic", "abc", "Default price: an amount like 24.99."],
  ])("marks %s invalid, and only it, with its error", async (name, typed, error) => {
    render(ProductsPage);

    const detail = await expand("Black PLA Basic");
    const input = field(detail, name);
    await userEvent.clear(input);
    if (typed) await userEvent.type(input, typed);
    await userEvent.tab();

    expect(stock.updateProduct).not.toHaveBeenCalled();
    expect(input).toHaveAttribute("aria-invalid", "true");
    for (const other of detail.querySelectorAll("input")) {
      if (other !== input) expect(other).toHaveAttribute("aria-invalid", "false");
    }
    expect(within(detail).getByRole("status")).toHaveTextContent(error);
    expect(within(detail).getByRole("status")).toHaveClass("error");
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
