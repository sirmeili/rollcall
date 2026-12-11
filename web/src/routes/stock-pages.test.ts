import { render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "#lib/api/client.ts";
import type { Role } from "#lib/roles.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { flush } from "../test/collection-fixtures.ts";
import {
  documentReloaded,
  event,
  me,
  product,
  spoolDetail,
  spoolRow,
  summary,
} from "../test/fixtures.ts";
import { open } from "../test/products-list-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "1" } as Record<string, string>, url: new URL("https://localhost/") },
}));
vi.mock("$app/state", () => ({ page: nav.page, navigating: { type: null } }));

const stock = vi.hoisted(() => ({
  getInventory: vi.fn(),
  listSpools: vi.fn(),
  moveSpools: vi.fn(),
  getSpool: vi.fn(),
  recordAction: vi.fn(),
  undoEvent: vi.fn(),
  updateSpool: vi.fn(),
  updateProduct: vi.fn(),
}));
vi.mock("#lib/api/stock.ts", () => stock);

const { session } = await import("#lib/auth/session.svelte.ts");
const InventoryPage = (await import("./+page.svelte")).default;
const SpoolsPage = (await import("./spools/+page.svelte")).default;
const SpoolPage = (await import("./spools/[id]/+page.svelte")).default;
const ProductsPage = (await import("./products/+page.svelte")).default;

function signedInAs(role: Role): void {
  session.user = me(role);
  session.loaded = true;
}

const BLACK = summary();
const PETG = summary({
  product: product({ id: 2, display_name: "Gray PETG", filament_type: "PETG" }),
  counts: { sealed: 3, open: 0, empty: 0, unknown: 0 },
  low_stock: false,
  open_spools: [],
});

beforeEach(() => {
  localStorage.clear();
  signedInAs("editor");
  stock.getInventory.mockResolvedValue([BLACK, PETG]);
});
afterEach(() => vi.resetAllMocks());

describe("Inventory page", () => {
  it("shows the totals and a card per product on hand", async () => {
    const gone = summary({
      product: product({ id: 3, display_name: "Red ABS", filament_type: "ABS" }),
      counts: { sealed: 0, open: 0, empty: 2, unknown: 0 },
    });
    stock.getInventory.mockResolvedValue([BLACK, PETG, gone]);
    render(InventoryPage);

    expect(await screen.findByRole("heading", { name: "Black PLA Basic" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Gray PETG" })).toBeInTheDocument();
    // Empty: not listed.
    expect(screen.queryByRole("heading", { name: "Red ABS" })).toBeNull();
    expect(screen.getByText("All 2")).toBeInTheDocument();
    expect(screen.getByText("4 sealed")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Low stock 1" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Nearly out 1" })).toBeInTheDocument();
  });

  it("says what the page shows", async () => {
    render(InventoryPage);

    expect(
      await screen.findByText("Every product on hand, by spool state, and what's on order."),
    ).toBeInTheDocument();
  });

  it("lists products on order with no spool on hand, and totals on order apart", async () => {
    const pink = summary({
      product: product({ id: 4, display_name: "Hot Pink PLA", filament_type: "TPU" }),
      counts: { sealed: 0, open: 0, empty: 0, unknown: 0 },
      low_stock: false,
      open_spools: [],
      available_g: 0,
      on_order: 2,
    });
    const red = summary({
      product: product({ id: 5, display_name: "Red PLA" }),
      counts: { sealed: 0, open: 0, empty: 2, unknown: 0 },
      open_spools: [],
      available_g: 0,
      on_order: 1,
    });
    const gone = summary({
      product: product({ id: 6, display_name: "Red ABS", filament_type: "ABS" }),
      counts: { sealed: 0, open: 0, empty: 2, unknown: 0 },
      open_spools: [],
    });
    stock.getInventory.mockResolvedValue([BLACK, PETG, pink, red, gone]);
    render(InventoryPage);

    const card = (await screen.findByRole("heading", { name: "Hot Pink PLA" })).closest("article");
    expect(within(card!).getByText("None in stock yet")).toBeInTheDocument();
    expect(within(card!).getByText("On order").nextElementSibling).toHaveTextContent("2");
    const restocked = screen.getByRole("heading", { name: "Red PLA" }).closest("article");
    expect(within(restocked!).getByText("None in stock")).toBeInTheDocument();
    // Low with spools on order: LOW stays.
    expect(within(restocked!).getByText("LOW")).toBeInTheDocument();
    // Nothing on hand and nothing on order: still not listed.
    expect(screen.queryByRole("heading", { name: "Red ABS" })).toBeNull();
    expect(screen.getByText("All 4")).toBeInTheDocument();
    // On order is never added to the stock counts.
    expect(screen.getByText("4 sealed")).toBeInTheDocument();
    expect(screen.getByText("3 on order")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    expect(screen.getByRole("button", { name: "TPU 1" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "TPU 1" }));
    await userEvent.click(screen.getByRole("button", { name: "Show 1 product" }));
    expect(screen.getByText("1 of 4")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "List" }));
    const rows = screen.getAllByRole("row");
    expect(within(rows[1]).getByLabelText("3 on order in all")).toBeInTheDocument();
    expect(within(rows[2]).getByLabelText("2 on order")).toBeInTheDocument();
  });

  it("shows on order on a phone, with its total", async () => {
    stock.getInventory.mockResolvedValue([BLACK, { ...PETG, on_order: 2 }]);
    viewport().phone = true;
    try {
      render(InventoryPage);
      const row = await screen.findByRole("button", { name: /Gray PETG/ });

      expect(within(row).getByLabelText("2 on order")).toBeInTheDocument();
      expect(screen.getByText("Order").nextElementSibling).toHaveTextContent("2");
    } finally {
      viewport().phone = false;
    }
  });

  it("filters to products on order only, with search, and clears it", async () => {
    const pink = summary({
      product: product({ id: 4, display_name: "Hot Pink PLA" }),
      counts: { sealed: 0, open: 0, empty: 0, unknown: 0 },
      low_stock: false,
      open_spools: [],
      available_g: 0,
      on_order: 2,
    });
    stock.getInventory.mockResolvedValue([BLACK, { ...PETG, on_order: 1 }, pink]);
    render(InventoryPage);
    await screen.findByRole("heading", { name: "Hot Pink PLA" });
    const names = () => screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent);

    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    const sheet = screen.getByRole("dialog", { name: "Filter" });
    await userEvent.click(within(sheet).getByRole("checkbox", { name: "On order only" }));
    await userEvent.click(within(sheet).getByRole("button", { name: "Show 2 products" }));
    expect(names()).toEqual(["Gray PETG", "Hot Pink PLA"]);
    expect(screen.getByText("2 of 3")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Filter, 1 on" })).toBeInTheDocument();

    await userEvent.type(screen.getByRole("searchbox"), "pink");
    expect(names()).toEqual(["Hot Pink PLA"]);
    await userEvent.clear(screen.getByRole("searchbox"));

    await userEvent.click(screen.getByRole("button", { name: "Clear" }));
    expect(names()).toEqual(["Black PLA Basic", "Gray PETG", "Hot Pink PLA"]);
    expect(screen.getByRole("button", { name: "Filter" })).toBeInTheDocument();
  });

  it("keeps Low first sorting as it was, with spools on order", async () => {
    const ordered = { ...BLACK, on_order: 4 };
    stock.getInventory.mockResolvedValue([PETG, ordered]);
    render(InventoryPage);
    await screen.findByRole("heading", { name: "Gray PETG" });

    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    await userEvent.click(screen.getByRole("button", { name: "Low first" }));
    await userEvent.click(screen.getByRole("button", { name: "Show 2 products" }));
    const names = screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
    expect(names).toEqual(["Black PLA Basic", "Gray PETG"]);
    expect(screen.getByText("LOW")).toBeInTheDocument();
  });

  it("opens searched for ?q=, from a low stock email's link", async () => {
    nav.page.url = new URL("https://localhost/?q=Gray%20PETG");
    try {
      render(InventoryPage);

      expect(await screen.findByRole("heading", { name: "Gray PETG" })).toBeInTheDocument();
      expect(screen.getByRole("searchbox")).toHaveValue("Gray PETG");
      expect(screen.queryByRole("heading", { name: "Black PLA Basic" })).toBeNull();
      expect(screen.getByText("1 of 2")).toBeInTheDocument();
    } finally {
      nav.page.url = new URL("https://localhost/");
    }
  });

  it("searches, filters, sorts and switches to a list", async () => {
    stock.getInventory.mockResolvedValue([PETG, BLACK]);
    render(InventoryPage);
    await screen.findByRole("heading", { name: "Gray PETG" });

    const names = () => screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
    expect(names()).toEqual(["Black PLA Basic", "Gray PETG"]);

    await userEvent.type(screen.getByRole("searchbox"), "gray");
    expect(names()).toEqual(["Gray PETG"]);
    expect(screen.getByText("1 of 2")).toBeInTheDocument();
    await userEvent.clear(screen.getByRole("searchbox"));

    await userEvent.click(screen.getByRole("button", { name: "Low stock 1" }));
    expect(names()).toEqual(["Black PLA Basic"]);
    await userEvent.click(screen.getByRole("button", { name: "Clear" }));

    // The sheet: PETG only, sorted by most stock.
    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    const sheet = screen.getByRole("dialog", { name: "Filter" });
    await userEvent.click(within(sheet).getByRole("button", { name: "Most stock" }));
    await userEvent.click(within(sheet).getByRole("button", { name: "Show 2 products" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(names()).toEqual(["Gray PETG", "Black PLA Basic"]);

    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    await userEvent.click(screen.getByRole("button", { name: "PETG 1" }));
    await userEvent.keyboard("{Escape}");
    expect(names()).toHaveLength(2);
    await userEvent.click(screen.getByRole("button", { name: "Filter" }));
    await userEvent.click(screen.getByRole("button", { name: "PETG 1" }));
    await userEvent.click(screen.getByRole("button", { name: "Show 1 product" }));
    expect(names()).toEqual(["Gray PETG"]);
    expect(screen.getByRole("button", { name: "PETG" })).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "List" }));
    expect(screen.getByRole("table")).toBeInTheDocument();
    expect(screen.getByText("1 of 2")).toBeInTheDocument();
    expect(localStorage.getItem("rc-inventory-view")).toBe("list");
    await userEvent.click(screen.getByRole("button", { name: "Cards" }));
    expect(screen.queryByRole("table")).toBeNull();
  });

  it("does not save the filters, unlike the view", async () => {
    const first = render(InventoryPage);
    await screen.findByRole("heading", { name: "Gray PETG" });
    await userEvent.type(screen.getByRole("searchbox"), "black");
    await userEvent.click(screen.getByRole("button", { name: "Low stock 1" }));
    expect(screen.queryByRole("heading", { name: "Gray PETG" })).toBeNull();
    first.unmount();

    render(InventoryPage);
    expect(await screen.findByRole("heading", { name: "Gray PETG" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Black PLA Basic" })).toBeInTheDocument();
    expect(screen.getByRole("searchbox")).toHaveValue("");
    const quick = screen.getByRole("group", { name: "Quick filters" });
    for (const chip of within(quick).getAllByRole("button")) {
      expect(chip).toHaveAttribute("aria-pressed", "false");
    }
    const keys = Array.from({ length: localStorage.length }, (_, i) => localStorage.key(i));
    expect(keys.filter((key) => key !== "rc-inventory-view")).toEqual([]);
  });

  it("says when nothing matches and clears the filters", async () => {
    render(InventoryPage);
    await screen.findByRole("heading", { name: "Gray PETG" });

    await userEvent.type(screen.getByRole("searchbox"), "nothing like it");
    expect(screen.getByText(/No products match/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Clear filters" }));
    expect(screen.getByRole("searchbox")).toHaveValue("");
    expect(screen.getByRole("heading", { name: "Gray PETG" })).toBeInTheDocument();
  });

  it("shows the compact list on a phone, without Cards and List", async () => {
    viewport().phone = true;
    try {
      render(InventoryPage);
      const row = await screen.findByRole("button", { name: /Gray PETG/ });

      expect(screen.queryByRole("group", { name: "View" })).toBeNull();
      expect(screen.queryByRole("heading", { name: "Gray PETG" })).toBeNull();
      await userEvent.click(row);
      expect(row).toHaveAttribute("aria-expanded", "true");
      expect(screen.getByText("None open")).toBeInTheDocument();
    } finally {
      viewport().phone = false;
    }
  });

  it("says when nothing is on hand", async () => {
    stock.getInventory.mockResolvedValue([
      summary({ counts: { sealed: 0, open: 0, empty: 3, unknown: 0 }, open_spools: [] }),
    ]);
    render(InventoryPage);

    expect(await screen.findByText(/Nothing on hand/)).toBeInTheDocument();
  });

  it("says when there are no products", async () => {
    stock.getInventory.mockResolvedValue([]);
    render(InventoryPage);

    expect(await screen.findByText(/No products yet/)).toBeInTheDocument();
  });

  it("offers a retry when loading fails", async () => {
    stock.getInventory.mockRejectedValueOnce(new ApiError(0, "down"));
    render(InventoryPage);

    expect(await screen.findByRole("alert")).toHaveTextContent("Cannot reach the server.");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("heading", { name: "Gray PETG" })).toBeInTheDocument();
  });
});

describe("Spools page", () => {
  const page = (items = [spoolRow(), spoolRow({ id: 2, location: "Dry box" })], total = 2) => ({
    items,
    total,
    limit: 50,
    offset: 0,
  });

  it("opens searched for ?q=, from Inventory's View spools", async () => {
    nav.page.url = new URL("https://localhost/spools?q=Gray+PETG");
    try {
      stock.listSpools.mockResolvedValue(page());
      render(SpoolsPage);

      expect(await screen.findByLabelText("Search spools")).toHaveValue("Gray PETG");
      await waitFor(() =>
        expect(stock.listSpools).toHaveBeenLastCalledWith(
          expect.objectContaining({ q: "Gray PETG" }),
          expect.any(AbortSignal),
        ),
      );
    } finally {
      nav.page.url = new URL("https://localhost/");
    }
  });

  it("offers an Editor Add spool at the top on desktop, leaving it to the bar on a phone", async () => {
    stock.listSpools.mockResolvedValue(page());
    const desktop = render(SpoolsPage);
    expect(await screen.findByRole("link", { name: "Add spool by hand" })).toHaveAttribute(
      "href",
      "/spools/new",
    );
    desktop.unmount();

    viewport().phone = true;
    try {
      render(SpoolsPage);
      expect(await screen.findByText("Showing 1–2 of 2")).toBeInTheDocument();
      expect(screen.queryByRole("link", { name: "Add spool by hand" })).toBeNull();
    } finally {
      viewport().phone = false;
    }
  });

  it("gives a Viewer no Add spool on desktop", async () => {
    signedInAs("viewer");
    stock.listSpools.mockResolvedValue(page());
    render(SpoolsPage);

    await screen.findByText("Showing 1–2 of 2");
    expect(screen.queryByRole("link", { name: "Add spool by hand" })).toBeNull();
  });

  it("lists spools with counts, filters and search", async () => {
    stock.listSpools.mockResolvedValue(page());
    render(SpoolsPage);

    expect(await screen.findByText("Showing 1–2 of 2")).toBeInTheDocument();
    expect(screen.getByText("8 spools · 4 sealed · 1 open · 3 empty")).toBeInTheDocument();
    expect(stock.listSpools).toHaveBeenLastCalledWith(
      { states: [], type: undefined, q: "", limit: 50, offset: 0 },
      expect.any(AbortSignal),
    );

    await userEvent.click(screen.getByRole("button", { name: "Empty" }));
    await waitFor(() =>
      expect(stock.listSpools).toHaveBeenLastCalledWith(
        expect.objectContaining({ states: ["empty"] }),
        expect.any(AbortSignal),
      ),
    );
    await userEvent.selectOptions(screen.getByLabelText("Type"), "PETG");
    await userEvent.type(screen.getByLabelText("Search spools"), "red");
    await waitFor(() =>
      expect(stock.listSpools).toHaveBeenLastCalledWith(
        expect.objectContaining({ type: "PETG", q: "red", states: ["empty"] }),
        expect.any(AbortSignal),
      ),
    );
  });

  it("pages through results", async () => {
    stock.listSpools.mockResolvedValue(page([spoolRow()], 120));
    render(SpoolsPage);
    await screen.findByText("Showing 1–1 of 120");

    expect(screen.getByRole("button", { name: "Previous" })).toBeDisabled();
    await userEvent.click(screen.getByRole("button", { name: "Next" }));
    await waitFor(() =>
      expect(stock.listSpools).toHaveBeenLastCalledWith(
        expect.objectContaining({ offset: 50 }),
        expect.any(AbortSignal),
      ),
    );
    await userEvent.click(screen.getByRole("button", { name: "Previous" }));
    await waitFor(() =>
      expect(stock.listSpools).toHaveBeenLastCalledWith(
        expect.objectContaining({ offset: 0 }),
        expect.any(AbortSignal),
      ),
    );
  });

  it("lets editors move the selected spools", async () => {
    stock.listSpools.mockResolvedValue(page());
    stock.moveSpools.mockResolvedValue([spoolRow(), spoolRow({ id: 2 })]);
    render(SpoolsPage);
    await screen.findByText("Showing 1–2 of 2");

    await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 1" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 2" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 2" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 2" }));
    expect(screen.getByText("2 spools selected")).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText("Move to"), "Shelf C");
    await userEvent.click(screen.getByRole("button", { name: "Move" }));

    expect(stock.moveSpools).toHaveBeenCalledWith([1, 2], "Shelf C");
    expect(await screen.findByRole("status")).toHaveTextContent("Moved 2 to Shelf C.");
    expect(screen.queryByText(/selected/)).toBeNull();
  });

  it("clears locations, and reports a failed move", async () => {
    stock.listSpools.mockResolvedValue(page());
    stock.moveSpools
      .mockResolvedValueOnce([spoolRow()])
      .mockRejectedValueOnce(new ApiError(403, "x"));
    render(SpoolsPage);
    await screen.findByText("Showing 1–2 of 2");

    await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 1" }));
    await userEvent.click(screen.getByRole("button", { name: "Move" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Cleared the location of 1.");

    await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 1" }));
    await userEvent.click(screen.getByRole("button", { name: "Move" }));
    expect(await screen.findByText("Your role cannot do that.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Clear" }));
    expect(screen.queryByText(/selected/)).toBeNull();
  });

  it("has no selection for viewers, and works without the counts", async () => {
    signedInAs("viewer");
    stock.getInventory.mockRejectedValue(new Error("down"));
    stock.listSpools.mockResolvedValue(page());
    render(SpoolsPage);

    await screen.findByText("Showing 1–2 of 2");
    expect(screen.queryByRole("checkbox")).toBeNull();
  });

  it("shows a load failure", async () => {
    stock.listSpools.mockRejectedValue(new ApiError(500, "boom"));
    render(SpoolsPage);

    expect(await screen.findByRole("alert")).toHaveTextContent("boom.");
  });

  describe("after Back or Forward", () => {
    it("captures the state filter, the type and the search set on the page", async () => {
      stock.listSpools.mockResolvedValue(page());
      const { component } = render(SpoolsPage);
      await screen.findByText("Showing 1–2 of 2");

      await userEvent.click(screen.getByRole("button", { name: "Empty" }));
      await userEvent.selectOptions(screen.getByLabelText("Type"), "PETG");
      await userEvent.type(screen.getByLabelText("Search spools"), "red");

      expect(component.snapshot.capture()).toEqual({ state: "empty", type: "PETG", search: "red" });
    });

    it("restores the filters, then lists the first page of the spools they pick", async () => {
      const unfiltered = page([spoolRow({ id: 1 }), spoolRow({ id: 2 })], 120);
      const restored = page([spoolRow({ id: 7, state: "empty" })], 1);
      stock.listSpools.mockImplementation(async (query: { q: string }) =>
        query.q === "red" ? restored : unfiltered,
      );
      const { component } = render(SpoolsPage);
      await screen.findByText("Showing 1–2 of 120");
      await userEvent.click(screen.getByRole("button", { name: "Next" }));

      component.snapshot.restore({ state: "empty", type: "PETG", search: "red" });

      expect(await screen.findByText("Showing 1–1 of 1")).toBeInTheDocument();
      expect(screen.getByRole("checkbox", { name: "Select spool 7" })).toBeInTheDocument();
      expect(screen.queryByRole("checkbox", { name: "Select spool 1" })).toBeNull();
      expect(stock.listSpools).toHaveBeenLastCalledWith(
        { states: ["empty"], type: "PETG", q: "red", limit: 50, offset: 0 },
        expect.any(AbortSignal),
      );
      expect(screen.getByRole("button", { name: "Empty" })).toHaveAttribute("aria-pressed", "true");
      expect(screen.getByRole("button", { name: "All" })).toHaveAttribute("aria-pressed", "false");
      expect(screen.getByLabelText("Type")).toHaveValue("PETG");
      expect(screen.getByLabelText("Search spools")).toHaveValue("red");
    });

    it("lists a restored search at once, in place of Inventory's ?q=", async () => {
      nav.page.url = new URL("https://localhost/spools?q=Gray+PETG");
      try {
        stock.listSpools.mockResolvedValue(page());
        const { component } = render(SpoolsPage);
        await screen.findByText("Showing 1–2 of 2");

        component.snapshot.restore({ state: "all", type: "All", search: "red" });
        await tick();

        // No wait for the search delay: the query has gone already.
        expect(stock.listSpools).toHaveBeenLastCalledWith(
          { states: [], type: undefined, q: "red", limit: 50, offset: 0 },
          expect.any(AbortSignal),
        );
        expect(screen.getByLabelText("Search spools")).toHaveValue("red");
      } finally {
        nav.page.url = new URL("https://localhost/");
      }
    });

    it("still waits for a pause in typing after restoring the filters already shown", async () => {
      stock.listSpools.mockResolvedValue(page());
      const { component } = render(SpoolsPage);
      await screen.findByText("Showing 1–2 of 2");

      component.snapshot.restore({ state: "all", type: "All", search: "" });
      await tick();
      await userEvent.type(screen.getByLabelText("Search spools"), "r");
      await tick();

      expect(stock.listSpools).not.toHaveBeenCalledWith(
        expect.objectContaining({ q: "r" }),
        expect.any(AbortSignal),
      );
      await waitFor(() =>
        expect(stock.listSpools).toHaveBeenLastCalledWith(
          expect.objectContaining({ q: "r" }),
          expect.any(AbortSignal),
        ),
      );
    });

    it("keeps the restored rows when the answer for the defaults comes in late", async () => {
      let answerDefaults: (answer: ReturnType<typeof page>) => void = () => {};
      stock.listSpools.mockImplementation((query: { q: string }) =>
        query.q === "red"
          ? Promise.resolve(page([spoolRow({ id: 7 })], 1))
          : new Promise((resolve) => (answerDefaults = resolve)),
      );
      const { component } = render(SpoolsPage);
      await waitFor(() => expect(stock.listSpools).toHaveBeenCalled());

      component.snapshot.restore({ state: "all", type: "All", search: "red" });
      await screen.findByText("Showing 1–1 of 1");
      answerDefaults(page([spoolRow({ id: 1 }), spoolRow({ id: 2 })], 2));
      await flush();

      expect(screen.getByText("Showing 1–1 of 1")).toBeInTheDocument();
      expect(screen.getByRole("checkbox", { name: "Select spool 7" })).toBeInTheDocument();
      expect(screen.queryByRole("checkbox", { name: "Select spool 1" })).toBeNull();
    });

    it("keeps the filters applied on a phone, not a draft in the sheet, and restores with the sheet closed", async () => {
      viewport().phone = true;
      try {
        stock.listSpools.mockResolvedValue(page());
        const left = render(SpoolsPage);
        await screen.findByText("Showing 1–2 of 2");
        await userEvent.click(screen.getByRole("button", { name: "Filter" }));
        let sheet = screen.getByRole("dialog", { name: "Filter" });
        await userEvent.click(within(sheet).getByRole("button", { name: "Open" }));
        await userEvent.click(await within(sheet).findByRole("button", { name: "Show 2 spools" }));
        // Half-edited, never applied: PETG.
        await userEvent.click(screen.getByRole("button", { name: "Filter, 1 on" }));
        sheet = screen.getByRole("dialog", { name: "Filter" });
        await userEvent.click(within(sheet).getByRole("button", { name: "PETG" }));

        const kept = left.component.snapshot.capture();
        expect(kept).toEqual({ state: "open", type: "All", search: "" });
        left.unmount();

        const { component } = render(SpoolsPage);
        component.snapshot.restore(kept);
        await waitFor(() =>
          expect(stock.listSpools).toHaveBeenLastCalledWith(
            { states: ["open"], type: undefined, q: "", limit: 50, offset: 0 },
            expect.any(AbortSignal),
          ),
        );
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(screen.getByRole("button", { name: "Filter, 1 on" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Open" })).toBeInTheDocument();
      } finally {
        viewport().phone = false;
      }
    });

    it("starts a reload at the defaults, searched for Inventory's ?q= if the address has one", async () => {
      documentReloaded();
      nav.page.url = new URL("https://localhost/spools?q=Gray+PETG");
      try {
        stock.listSpools.mockResolvedValue(page());
        const { component } = render(SpoolsPage);

        component.snapshot.restore({ state: "empty", type: "PETG", search: "red" });
        await screen.findByText("Showing 1–2 of 2");

        expect(screen.getByRole("button", { name: "All" })).toHaveAttribute("aria-pressed", "true");
        expect(screen.getByLabelText("Type")).toHaveValue("All");
        expect(screen.getByLabelText("Search spools")).toHaveValue("Gray PETG");
        expect(stock.listSpools).toHaveBeenCalledExactlyOnceWith(
          { states: [], type: undefined, q: "Gray PETG", limit: 50, offset: 0 },
          expect.any(AbortSignal),
        );
      } finally {
        nav.page.url = new URL("https://localhost/");
      }
    });

    it("starts at the defaults on a fresh visit", async () => {
      stock.listSpools.mockResolvedValue(page());
      const { component } = render(SpoolsPage);
      await screen.findByText("Showing 1–2 of 2");

      expect(screen.getByRole("button", { name: "All" })).toHaveAttribute("aria-pressed", "true");
      expect(screen.getByLabelText("Type")).toHaveValue("All");
      expect(screen.getByLabelText("Search spools")).toHaveValue("");
      expect(component.snapshot.capture()).toEqual({ state: "all", type: "All", search: "" });
      expect(stock.listSpools).toHaveBeenLastCalledWith(
        { states: [], type: undefined, q: "", limit: 50, offset: 0 },
        expect.any(AbortSignal),
      );
    });
  });

  describe("on a phone", () => {
    beforeEach(() => (viewport().phone = true));
    afterEach(() => (viewport().phone = false));

    it("filters from a sheet behind a Filter button, in place of the chips and Type", async () => {
      // The server's total follows the state asked for, so Show N can be checked.
      stock.listSpools.mockImplementation(async (query: { states: string[] }) =>
        page([spoolRow()], query.states.includes("open") ? 1 : 2),
      );
      render(SpoolsPage);
      await screen.findByText("Showing 1–1 of 2");

      expect(screen.queryByRole("group", { name: "Filter by state" })).toBeNull();
      expect(screen.queryByLabelText("Type")).toBeNull();
      const filterButton = screen.getByRole("button", { name: "Filter" });
      await userEvent.click(filterButton);

      const sheet = screen.getByRole("dialog", { name: "Filter" });
      await userEvent.click(within(sheet).getByRole("button", { name: "Open" }));
      await userEvent.click(within(sheet).getByRole("button", { name: "PETG" }));
      await userEvent.click(await within(sheet).findByRole("button", { name: "Show 1 spool" }));

      expect(screen.queryByRole("dialog")).toBeNull();
      await waitFor(() =>
        expect(stock.listSpools).toHaveBeenLastCalledWith(
          { states: ["open"], type: "PETG", q: "", limit: 50, offset: 0 },
          expect.any(AbortSignal),
        ),
      );
      expect(screen.getByRole("button", { name: "Filter, 2 on" })).toBeInTheDocument();

      // The chip's label reopens the sheet; Escape leaves the filters as they were.
      await userEvent.click(screen.getByRole("button", { name: "Open · PETG" }));
      expect(screen.getByRole("dialog", { name: "Filter" })).toBeInTheDocument();
      await userEvent.keyboard("{Escape}");
      expect(screen.queryByRole("dialog")).toBeNull();

      await userEvent.click(screen.getByRole("button", { name: "Clear the filters" }));
      expect(screen.getByRole("button", { name: "Filter" })).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Open · PETG" })).toBeNull();
    });

    it("lists each spool as a compact row, with a loaded spool's slot as its location", async () => {
      const slot = { printer_id: 1, printer_name: "P1S", ams_index: 0, tray_index: 1 };
      stock.listSpools.mockResolvedValue(
        page(
          [
            spoolRow({ location: "Dry box 1", ams_slot: slot, remaining_pct: 8 }),
            spoolRow({ id: 2, state: "sealed", location: null, placeholder: true }),
            spoolRow({ id: 3, remaining_pct: null }),
          ],
          3,
        ),
      );
      render(SpoolsPage);
      await screen.findByText("Showing 1–3 of 3");

      expect(screen.queryByRole("table")).toBeNull();
      const loaded = screen.getByRole("button", { name: /#1/ });
      expect(loaded).toHaveTextContent("#1 · AMS 1, slot 2 on P1S");
      expect(loaded).not.toHaveTextContent("Dry box 1");
      expect(loaded).toHaveTextContent("8%");
      expect(loaded).toHaveTextContent("Open");
      expect(screen.getByRole("button", { name: /#2/ })).toHaveTextContent("#2 · no tag yet · —");
      expect(screen.getByRole("button", { name: /#3/ })).toHaveTextContent("Not seen by the AMS");

      // Expanded, the loaded spool's slot is its location; a sealed spool has nothing left to show.
      await userEvent.click(loaded);
      expect(document.getElementById("spool-detail-1")).toHaveTextContent(
        "Location AMS 1, slot 2 on P1S Left 8%",
      );
      await userEvent.click(screen.getByRole("button", { name: /#2/ }));
      expect(document.getElementById("spool-detail-2")).toHaveTextContent("Location — Left —");
    });

    it("says when nothing matches, and offers Show spools when the count fails", async () => {
      stock.listSpools.mockResolvedValueOnce(page([], 0)).mockRejectedValue(new Error("down"));
      render(SpoolsPage);
      expect(await screen.findByText("No spools match.")).toBeInTheDocument();

      await userEvent.click(screen.getByRole("button", { name: "Filter" }));
      expect(
        await within(screen.getByRole("dialog")).findByRole("button", { name: "Show spools" }),
      ).toBeInTheDocument();
    });

    it("expands one row at a time, but not when its checkbox is ticked", async () => {
      stock.listSpools.mockResolvedValue(page());
      render(SpoolsPage);
      await screen.findByText("Showing 1–2 of 2");
      const first = screen.getByRole("button", { name: /#1/ });
      const second = screen.getByRole("button", { name: /#2/ });

      await userEvent.click(first);
      expect(first).toHaveAttribute("aria-expanded", "true");
      expect(screen.getByRole("link", { name: "View spool" })).toHaveAttribute("href", "/spools/1");
      expect(screen.getByText("Received")).toBeInTheDocument();

      await userEvent.click(second);
      expect(first).toHaveAttribute("aria-expanded", "false");
      expect(second).toHaveAttribute("aria-expanded", "true");
      await userEvent.click(second);
      expect(second).toHaveAttribute("aria-expanded", "false");

      await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 1" }));
      expect(first).toHaveAttribute("aria-expanded", "false");
    });

    it("moves the ticked spools from a bar pinned above the bottom bar", async () => {
      stock.listSpools.mockResolvedValue(page());
      stock.moveSpools.mockResolvedValue([spoolRow(), spoolRow({ id: 2 })]);
      render(SpoolsPage);
      await screen.findByText("Showing 1–2 of 2");

      await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 1" }));
      await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 2" }));
      const bar = screen.getByRole("form", { name: "Move selected spools" });
      expect(bar).toHaveTextContent("2 selected");
      await userEvent.click(within(bar).getByRole("button", { name: "Clear" }));
      expect(screen.queryByRole("form")).toBeNull();

      await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 2" }));
      await userEvent.type(screen.getByLabelText("Move to"), "Shelf C");
      await userEvent.click(screen.getByRole("button", { name: "Move" }));
      expect(stock.moveSpools).toHaveBeenCalledWith([2], "Shelf C");
      expect(await screen.findByRole("status")).toHaveTextContent("Moved 2 to Shelf C.");
    });

    it("unticks everything and goes back to the first page when the search changes", async () => {
      stock.listSpools.mockResolvedValue(page([spoolRow()], 120));
      render(SpoolsPage);
      await screen.findByText("Showing 1–1 of 120");

      await userEvent.click(screen.getByRole("button", { name: "Next" }));
      await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 1" }));
      expect(screen.getByRole("form", { name: "Move selected spools" })).toBeInTheDocument();
      await userEvent.type(screen.getByLabelText("Search spools"), "x");

      expect(screen.queryByRole("form")).toBeNull();
      await waitFor(() =>
        expect(stock.listSpools).toHaveBeenLastCalledWith(
          expect.objectContaining({ q: "x", offset: 0 }),
          expect.any(AbortSignal),
        ),
      );
    });

    it("gives Viewers no checkboxes", async () => {
      signedInAs("viewer");
      stock.listSpools.mockResolvedValue(page());
      render(SpoolsPage);
      await screen.findByText("Showing 1–2 of 2");

      expect(screen.queryByRole("checkbox")).toBeNull();
      expect(screen.getByRole("button", { name: /#1/ })).toBeInTheDocument();
    });

    it("clears the filters from the sheet or with Clear under the search", async () => {
      stock.listSpools.mockResolvedValue(page());
      render(SpoolsPage);
      await screen.findByText("Showing 1–2 of 2");

      await userEvent.click(screen.getByRole("button", { name: "Filter" }));
      let sheet = screen.getByRole("dialog", { name: "Filter" });
      await userEvent.click(within(sheet).getByRole("button", { name: "Empty" }));
      await userEvent.click(within(sheet).getByRole("button", { name: "Clear" }));
      const states = within(sheet).getByRole("group", { name: "State" });
      expect(within(states).getByRole("button", { name: "All" })).toHaveAttribute(
        "aria-pressed",
        "true",
      );
      await userEvent.click(within(sheet).getByRole("button", { name: "Close" }));

      await userEvent.click(screen.getByRole("button", { name: "Filter" }));
      sheet = screen.getByRole("dialog", { name: "Filter" });
      await userEvent.click(within(sheet).getByRole("button", { name: "Sealed" }));
      await userEvent.click(await within(sheet).findByRole("button", { name: "Show 2 spools" }));
      expect(screen.getByRole("button", { name: "Filter, 1 on" })).toBeInTheDocument();

      await userEvent.click(screen.getByRole("button", { name: "Clear" }));
      expect(screen.getByRole("button", { name: "Filter" })).toBeInTheDocument();
    });
  });
});

describe("Spool detail page", () => {
  beforeEach(() => {
    nav.page.params = { id: "1" };
  });

  it("shows the spool, its history and tag data", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail({ placeholder: true }));
    render(SpoolPage);

    expect(await screen.findByRole("heading", { name: "Black PLA Basic" })).toBeInTheDocument();
    expect(stock.getSpool).toHaveBeenCalledWith(1);
    expect(screen.getByText(/Spool #1 · PLA · #000000/)).toBeInTheDocument();
    expect(screen.getByText("No tag yet")).toBeInTheDocument();
    expect(screen.getByText(/^Open since/)).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "History" })).toBeInTheDocument();
    expect(screen.getByText("GFA00")).toBeInTheDocument();
  });

  it("records an action and shows the outcome", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail());
    stock.recordAction.mockResolvedValue({
      outcome: "applied",
      event: event({ type: "empty" }),
      spool: spoolDetail({ state: "empty", emptied_at: "2026-11-05T12:00:00Z" }),
    });
    render(SpoolPage);

    await userEvent.click(await screen.findByRole("button", { name: "Mark empty" }));

    expect(stock.recordAction).toHaveBeenCalledWith(1, "empty");
    expect(await screen.findByRole("status")).toHaveTextContent("Recorded.");
    expect(screen.getByRole("button", { name: "Reopen (correction)" })).toBeInTheDocument();
  });

  it("reports a refused action", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail());
    stock.recordAction.mockRejectedValue(new ApiError(422, "not allowed"));
    render(SpoolPage);

    await userEvent.click(await screen.findByRole("button", { name: "Mark empty" }));

    expect(await screen.findByRole("status")).toHaveTextContent("not allowed.");
  });

  it("undoes an event and reloads", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail());
    stock.undoEvent
      .mockResolvedValueOnce({})
      .mockRejectedValueOnce(new ApiError(409, "already undone"));
    render(SpoolPage);

    await userEvent.click((await screen.findAllByRole("button", { name: /^Undo Opened/ }))[0]);
    expect(stock.undoEvent).toHaveBeenCalledWith("e2");
    expect(await screen.findByText("Undid “Opened”.")).toBeInTheDocument();
    expect(stock.getSpool).toHaveBeenCalledTimes(2);

    await userEvent.click(screen.getAllByRole("button", { name: /^Undo/ })[0]);
    expect(await screen.findByText("already undone.")).toBeInTheDocument();
  });

  it("saves location and notes", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail());
    stock.updateSpool.mockResolvedValue(spoolDetail({ location: "Dry box" }));
    render(SpoolPage);

    const location = await screen.findByLabelText("Location");
    await userEvent.clear(location);
    await userEvent.type(location, "Dry box");
    await userEvent.click(screen.getByRole("button", { name: "Save notes" }));

    expect(stock.updateSpool).toHaveBeenCalledWith(1, { location: "Dry box", notes: "Dried 8 h" });
    expect(await screen.findByText("Saved")).toBeInTheDocument();
  });

  it("shows net weight and grams left as estimates", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail({ net_weight_g: 1000, grams_left_g: null }));
    render(SpoolPage);

    const grams = await screen.findByRole("region", { name: "Grams" });
    expect(within(grams).getByText("about 1000 g")).toBeInTheDocument();
    expect(within(grams).getByText("unknown")).toBeInTheDocument();
    expect(within(grams).queryByRole("spinbutton")).toBeNull();
  });

  it("shows held and available grams to everyone", async () => {
    stock.getSpool.mockResolvedValue(
      spoolDetail({ grams_left_g: 620, held_g: 200, available_g: 420, holding_requests: null }),
    );
    render(SpoolPage);

    const grams = await screen.findByRole("region", { name: "Grams" });
    expect(within(grams).getByText("Held").nextElementSibling).toHaveTextContent("about 200 g");
    expect(within(grams).getByText("Available").nextElementSibling).toHaveTextContent(
      "about 420 g",
    );
    expect(within(grams).queryByText(/over-held/i)).toBeNull();
    expect(within(grams).queryByText("Held for")).toBeNull();
  });

  it("lists the requests holding the spool, linked, for Editors and Admins", async () => {
    signedInAs("editor");
    stock.getSpool.mockResolvedValue(
      spoolDetail({
        held_g: 500,
        holding_requests: [
          { id: 7, title: "Lamp shade" },
          { id: 9, title: "Vase" },
        ],
      }),
    );
    render(SpoolPage);

    const grams = await screen.findByRole("region", { name: "Grams" });
    expect(within(grams).getByRole("link", { name: "Lamp shade" })).toHaveAttribute(
      "href",
      "/requests/7",
    );
    expect(within(grams).getByRole("link", { name: "Vase" })).toHaveAttribute(
      "href",
      "/requests/9",
    );
  });

  it("shows an over-held spool as none available, with a note", async () => {
    stock.getSpool.mockResolvedValue(
      spoolDetail({ grams_left_g: 300, held_g: 500, available_g: 0, over_held: true }),
    );
    render(SpoolPage);

    const grams = await screen.findByRole("region", { name: "Grams" });
    expect(within(grams).getByText("Available").nextElementSibling).toHaveTextContent("about 0 g");
    expect(within(grams).getByText("Over-held: more is held than is left.")).toBeInTheDocument();
  });

  it("lets an Admin edit net weight and grams left", async () => {
    signedInAs("admin");
    stock.getSpool.mockResolvedValue(spoolDetail({ net_weight_g: 1000, grams_left_g: 620 }));
    stock.updateSpool.mockResolvedValue(spoolDetail({ net_weight_g: 750, grams_left_g: 300 }));
    render(SpoolPage);

    const net = await screen.findByLabelText("Net weight (g)");
    const left = screen.getByLabelText("Grams left (g)");
    expect(net).toHaveValue(1000);
    expect(left).toHaveValue(620);
    await userEvent.clear(net);
    await userEvent.type(net, "750");
    await userEvent.clear(left);
    await userEvent.type(left, "300");
    await userEvent.click(screen.getByRole("button", { name: "Save grams" }));

    expect(stock.updateSpool).toHaveBeenCalledWith(1, { net_weight_g: 750, grams_left_g: 300 });
    expect(await screen.findByText("Saved grams")).toBeInTheDocument();
  });

  it("leaves unknown grams left alone when an Admin saves only the net weight", async () => {
    signedInAs("admin");
    stock.getSpool.mockResolvedValue(spoolDetail({ net_weight_g: 1000, grams_left_g: null }));
    stock.updateSpool.mockResolvedValue(spoolDetail({ net_weight_g: 500, grams_left_g: null }));
    render(SpoolPage);

    const net = await screen.findByLabelText("Net weight (g)");
    expect(screen.getByLabelText("Grams left (g)")).toHaveValue(null);
    await userEvent.clear(net);
    await userEvent.type(net, "500");
    await userEvent.click(screen.getByRole("button", { name: "Save grams" }));

    expect(stock.updateSpool).toHaveBeenCalledWith(1, { net_weight_g: 500 });
  });

  it("shows why the server refused the grams", async () => {
    signedInAs("admin");
    stock.getSpool.mockResolvedValue(spoolDetail({ net_weight_g: 1000, grams_left_g: 620 }));
    stock.updateSpool.mockRejectedValue(
      new ApiError(422, "x", {
        problems: { grams_left_g: "Grams left must be 0 to the net weight, 1,000 g." },
      }),
    );
    render(SpoolPage);

    const left = await screen.findByLabelText("Grams left (g)");
    await userEvent.clear(left);
    await userEvent.type(left, "2000");
    await userEvent.click(screen.getByRole("button", { name: "Save grams" }));

    expect(
      await screen.findByText("Grams left must be 0 to the net weight, 1,000 g."),
    ).toBeInTheDocument();
  });

  it("shows other failures to save the grams", async () => {
    signedInAs("admin");
    stock.getSpool.mockResolvedValue(spoolDetail());
    stock.updateSpool.mockRejectedValue(new ApiError(403, "requires the admin role"));
    render(SpoolPage);

    const save = await screen.findByRole("button", { name: "Save grams" });
    expect(save).toBeDisabled();
    await userEvent.type(screen.getByLabelText("Grams left (g)"), "0");
    await userEvent.click(save);

    expect(await screen.findByText("Your role cannot do that.")).toBeInTheDocument();
  });

  it("does not let Editors edit grams", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail());
    render(SpoolPage);

    await screen.findByRole("region", { name: "Grams" });
    expect(screen.queryByLabelText("Net weight (g)")).toBeNull();
    expect(screen.queryByRole("button", { name: "Save grams" })).toBeNull();
  });

  it("is read-only for viewers", async () => {
    signedInAs("viewer");
    stock.getSpool.mockResolvedValue(spoolDetail());
    render(SpoolPage);

    await screen.findByRole("heading", { name: "Black PLA Basic" });
    expect(screen.queryByRole("button", { name: /Mark|Undo|Save/ })).toBeNull();
  });

  it("says when the spool does not exist", async () => {
    stock.getSpool.mockRejectedValue(new ApiError(404, "no such spool"));
    render(SpoolPage);

    expect(await screen.findByRole("alert")).toHaveTextContent("Not found");
  });

  it("refuses an ID that is not a number", async () => {
    nav.page.params = { id: "abc" };
    render(SpoolPage);

    expect(await screen.findByRole("alert")).toHaveTextContent("Not found");
    expect(stock.getSpool).not.toHaveBeenCalled();
  });
});

describe("Products page", () => {
  it("saves only the changed products", async () => {
    stock.updateProduct.mockResolvedValue({ ...PETG.product, nearly_out_pct: 25 });
    render(ProductsPage);

    await open("Gray PETG");
    const petgPct = screen.getByLabelText(/Nearly-out % for Gray PETG/);
    await userEvent.clear(petgPct);
    await userEvent.type(petgPct, "25");

    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(2, { nearly_out_pct: 25 });
    expect(await screen.findByText("Saved")).toBeInTheDocument();
    expect(stock.getInventory).toHaveBeenCalledTimes(2);
  });

  it("edits the almost-gone % next to the nearly-out %", async () => {
    stock.updateProduct.mockResolvedValue(product());
    render(ProductsPage);
    await open("Black PLA Basic");

    const [blackPct] = await screen.findAllByLabelText(/Almost-gone % for/);
    expect(blackPct).toHaveValue(5);
    await userEvent.clear(blackPct);
    await userEvent.type(blackPct, "0");
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(1, { almost_gone_pct: 0 });
  });

  it("says why an almost-gone % not lower than the nearly-out % is refused", async () => {
    render(ProductsPage);
    await open("Black PLA Basic");

    const [nearlyOut] = await screen.findAllByLabelText(/Nearly-out % for/);
    await userEvent.clear(nearlyOut);
    await userEvent.type(nearlyOut, "5");

    expect(
      screen.getByText("Almost gone: lower than Nearly out, or 0 for off."),
    ).toBeInTheDocument();
    await userEvent.tab();
    expect(stock.updateProduct).not.toHaveBeenCalled();
  });

  it("blocks saving bad values", async () => {
    render(ProductsPage);
    await open("Black PLA Basic");

    const [name] = await screen.findAllByLabelText(/Display name for/);
    await userEvent.clear(name);

    expect(screen.getByText("Enter a name.")).toBeInTheDocument();
    await userEvent.tab();
    expect(stock.updateProduct).not.toHaveBeenCalled();
  });

  it("keeps unsaved edits and says which failed", async () => {
    stock.updateProduct.mockRejectedValue(new ApiError(422, "too long"));
    render(ProductsPage);
    await open("Black PLA Basic");

    const [name] = await screen.findAllByLabelText(/Display name for/);
    await userEvent.type(name, " v2");
    await userEvent.tab();

    expect(await screen.findByText("Not saved. too long.")).toBeInTheDocument();
    expect(screen.getAllByLabelText(/Display name for/)[0]).toHaveValue("Black PLA Basic v2");
  });

  it("reports a failed reload after saving", async () => {
    stock.updateProduct.mockResolvedValue(product());
    render(ProductsPage);
    await open("Black PLA Basic");

    const [threshold] = await screen.findAllByLabelText(/Low-stock threshold/);
    await userEvent.type(threshold, "0");
    stock.getInventory.mockRejectedValueOnce(new ApiError(0, "down"));
    await userEvent.tab();

    expect(await screen.findByRole("alert")).toHaveTextContent("Cannot reach the server.");
  });

  it("is read-only for viewers", async () => {
    signedInAs("viewer");
    render(ProductsPage);

    await open("Black PLA Basic");
    const list = screen.getByRole("list", { name: "Products" });
    expect(within(list).queryByRole("textbox")).toBeNull();
    expect(within(list).queryByRole("spinbutton")).toBeNull();
    expect(within(list).queryByRole("status")).toBeNull();
    expect(screen.queryByRole("button", { name: "Save changes" })).toBeNull();
  });

  it("says when there are no products, or loading failed", async () => {
    stock.getInventory.mockResolvedValueOnce([]);
    const { unmount } = render(ProductsPage);
    expect(await screen.findByText(/No products yet/)).toBeInTheDocument();
    unmount();

    stock.getInventory.mockRejectedValueOnce(new ApiError(0, "down"));
    render(ProductsPage);
    expect(await screen.findByRole("alert")).toHaveTextContent("Cannot reach the server.");
  });
});
