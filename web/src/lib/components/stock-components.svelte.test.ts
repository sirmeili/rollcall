import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import Header from "#lib/components/Header.svelte";
import InventoryCard from "#lib/components/inventory/InventoryCard.svelte";
import InventoryTable from "#lib/components/inventory/InventoryTable.svelte";
import TotalsLine from "#lib/components/inventory/TotalsLine.svelte";
import Nav from "#lib/components/Nav.svelte";
import ProductList from "#lib/components/products/ProductList.svelte";
import ActionCard from "#lib/components/spool/ActionCard.svelte";
import History from "#lib/components/spool/History.svelte";
import LeftOnSpool from "#lib/components/spool/LeftOnSpool.svelte";
import TagData from "#lib/components/spool/TagData.svelte";
import WhereNotes from "#lib/components/spool/WhereNotes.svelte";
import MoveBar from "#lib/components/spools/MoveBar.svelte";
import SpoolTable from "#lib/components/spools/SpoolTable.svelte";
import AppearanceChoice from "#lib/components/account/AppearanceChoice.svelte";
import PctBar from "#lib/components/ui/PctBar.svelte";
import Ring from "#lib/components/ui/Ring.svelte";
import StateChip from "#lib/components/ui/StateChip.svelte";
import { NAV, visibleNav } from "#lib/nav.ts";
import { draftOf } from "#lib/products.ts";
import { Theme } from "#lib/theme.svelte.ts";
import { event, me, product, spoolDetail, spoolRow, summary, tag } from "../../test/fixtures.ts";

function freshStorage(): Storage {
  const data = new Map<string, string>();
  return {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => void data.set(key, value),
  } as Storage;
}

describe("ui pieces", () => {
  it("draws the ring in the tag's color", () => {
    const { container } = render(Ring, { rgba: "00AE42FF", size: "sm" });

    const ring = container.querySelector(".ring") as HTMLElement;
    expect(ring.style.borderColor).toBe("rgb(0, 174, 66)");
    expect(ring).toHaveClass("sm");
    expect(ring).toHaveAttribute("aria-hidden", "true");
  });

  it("labels states", () => {
    render(StateChip, { state: "empty" });

    expect(screen.getByText("Empty")).toHaveClass("empty");
  });

  it("shows a bar, or a note when the AMS has not reported", () => {
    const { container, rerender } = render(PctBar, { pct: 9, low: true });

    expect(screen.getByText("9%")).toHaveClass("low");
    expect((container.querySelector(".bar span") as HTMLElement).style.width).toBe("9%");

    rerender({ pct: 140 });
    expect((container.querySelector(".bar span") as HTMLElement).style.width).toBe("100%");

    rerender({ pct: null });
    expect(screen.getByText("Not seen by the AMS")).toBeInTheDocument();
  });
});

describe("header", () => {
  it("links each page and marks the current one", () => {
    render(Nav, { items: visibleNav(me("viewer")), current: NAV[1] });

    expect(screen.getByRole("link", { name: "Spools" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("link", { name: "Inventory" })).not.toHaveAttribute("aria-current");
  });

  it("shows the Review count only when something is waiting", () => {
    const { rerender } = render(Nav, {
      items: visibleNav(me("viewer")),
      current: undefined,
      badges: { "/review": 4 },
    });

    expect(screen.getByRole("link", { name: "Review, 4 waiting" })).toBeInTheDocument();
    rerender({ badges: { "/review": 0 } });
    expect(screen.getByRole("link", { name: "Review" })).toBeInTheDocument();
  });

  it("has the account button, and no theme control", () => {
    render(Header, {
      user: me("admin"),
      pathname: "/account",
      reviewCount: 2,
    });

    expect(screen.getByRole("link", { name: "RollCall" })).toHaveAttribute("href", "/");
    const account = screen.getByRole("link", { name: "frank" });
    expect(account).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("link", { name: "Users" })).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Account" })).toBeNull();
    expect(screen.getByRole("link", { name: "Review, 2 waiting" })).toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "Theme" })).toBeNull();
  });

  it("shows the count of open suggestions on the Shopping list link", () => {
    render(Header, { user: me("viewer"), pathname: "/", reviewCount: 0, shoppingCount: 2 });

    expect(screen.getByRole("link", { name: "Shopping list, 2 suggested" })).toHaveAttribute(
      "href",
      "/shopping-list",
    );
  });

  it("has a Scan button only in the phone app", () => {
    const props = {
      user: me("viewer"),
      pathname: "/",
      reviewCount: 0,
    };
    const header = render(Header, props);
    expect(screen.queryByRole("link", { name: "Scan" })).toBeNull();

    header.rerender({ ...props, scan: true });
    expect(screen.getByRole("link", { name: "Scan" })).toHaveAttribute("href", "/scan");
  });

  it("offers light, dark and system on Account", async () => {
    const theme = new Theme(document.createElement("html"), freshStorage(), undefined);
    render(AppearanceChoice, { theme });

    const group = screen.getByRole("group", { name: "Appearance" });
    expect(within(group).getAllByRole("button")).toHaveLength(3);
    expect(screen.getByRole("button", { name: "System" })).toHaveAttribute("aria-pressed", "true");
    await userEvent.click(screen.getByRole("button", { name: "Dark" }));
    expect(theme.choice).toBe("dark");
    expect(screen.getByRole("button", { name: "Dark" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText(/Saved on this device/)).toBeInTheDocument();
  });
});

describe("inventory", () => {
  const TOTALS = { sealed: 14, open: 9, empty: 23, onOrder: 6, nearlyOut: 2, lowStock: 3 };

  it("shows the totals", () => {
    render(TotalsLine, { totals: TOTALS, countText: "5 of 11" });

    expect(screen.getByText("5 of 11")).toBeInTheDocument();
    expect(screen.getByText("14 sealed")).toBeInTheDocument();
    expect(screen.getByText("9 open")).toBeInTheDocument();
    expect(screen.getByText("23 used")).toBeInTheDocument();
    expect(screen.getByText("6 on order")).toBeInTheDocument();
  });

  it("shows on order on a card, 0 included", () => {
    const { unmount } = render(InventoryCard, { item: summary() });

    expect(screen.getByText("On order").nextElementSibling).toHaveTextContent("0");
    unmount();
    render(InventoryCard, { item: summary({ on_order: 2 }) });
    expect(screen.getByText("On order").nextElementSibling).toHaveTextContent("2");
  });

  it("says a card on order only has none in stock", () => {
    const { unmount } = render(InventoryCard, {
      item: summary({
        counts: { sealed: 0, open: 0, empty: 0, unknown: 0 },
        low_stock: false,
        open_spools: [],
        available_g: 0,
        on_order: 2,
      }),
    });

    expect(screen.getByText("None in stock yet")).toBeInTheDocument();
    unmount();
    render(InventoryCard, {
      item: summary({
        counts: { sealed: 0, open: 0, empty: 2, unknown: 0 },
        open_spools: [],
        available_g: 0,
        on_order: 1,
      }),
    });
    expect(screen.getByText("None in stock")).toBeInTheDocument();
    // Still low: on order does not change LOW.
    expect(screen.getByText("LOW")).toBeInTheDocument();
  });

  it("shows on order in the table, after Empty, with its total", () => {
    render(InventoryTable, {
      items: [
        summary(),
        summary({
          product: product({ id: 2, display_name: "Hot Pink" }),
          counts: { sealed: 0, open: 0, empty: 0, unknown: 0 },
          low_stock: false,
          open_spools: [],
          available_g: 0,
          on_order: 2,
        }),
      ],
      totals: TOTALS,
      countText: "All 2",
    });

    const headings = screen.getAllByRole("columnheader").map((th) => th.textContent);
    expect(headings.slice(2, 6)).toEqual(["Sealed", "Open", "Empty", "On order"]);
    const rows = screen.getAllByRole("row");
    expect(within(rows[1]).getByLabelText("6 on order in all")).toHaveTextContent("6");
    expect(within(rows[2]).getByLabelText("0 on order")).toHaveTextContent("0");
    expect(within(rows[3]).getByLabelText("2 on order")).toHaveTextContent("2");
    expect(within(rows[3]).getByText("None in stock yet")).toBeInTheDocument();
  });

  it("draws a card with counts, bars and badges", () => {
    render(InventoryCard, {
      item: summary({
        product: product({ provisional: true }),
        open_spools: [
          { id: 3, remaining_pct: 12, nearly_out: true },
          { id: 4, remaining_pct: null, nearly_out: false },
        ],
      }),
    });

    expect(screen.getByRole("heading", { name: "Black PLA Basic" })).toBeInTheDocument();
    expect(screen.getByText("#000000")).toBeInTheDocument();
    expect(screen.getByText("LOW")).toBeInTheDocument();
    expect(screen.getByText("Empty").nextElementSibling).toHaveTextContent("3");
    expect(screen.getByRole("link", { name: "Open spool, 12 percent left" })).toHaveAttribute(
      "href",
      "/spools/3",
    );
    expect(
      screen.getByRole("link", { name: "Open spool, not seen by the AMS" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Low at 2 sealed or fewer")).toBeInTheDocument();
    expect(screen.getByText("Added by hand")).toBeInTheDocument();
  });

  it("shows the grams available, or unknown when an open spool's grams are", () => {
    const { unmount } = render(InventoryCard, { item: summary({ available_g: 1120 }) });

    expect(screen.getByText("about 1120 g available")).toBeInTheDocument();
    unmount();
    render(InventoryCard, { item: summary({ available_unknown: true }) });
    expect(screen.getByText("grams available unknown")).toBeInTheDocument();
  });

  it("leaves out the open spools section when none are open", () => {
    render(InventoryCard, { item: summary({ low_stock: false, open_spools: [] }) });

    expect(screen.queryByText("Open spools · left")).toBeNull();
    expect(screen.queryByText("LOW")).toBeNull();
  });

  it("lists the same data as a table", () => {
    render(InventoryTable, {
      items: [
        summary(),
        summary({
          product: product({
            id: 2,
            display_name: "Red",
            low_stock_threshold: 0,
            provisional: true,
          }),
          low_stock: false,
          open_spools: [],
        }),
        summary({ product: product({ id: 3, display_name: "Blue" }), low_stock: false }),
        summary({
          product: product({ id: 4, display_name: "PETG HF", provisional: true, from_ams: true }),
          low_stock: false,
        }),
      ],
      totals: TOTALS,
      countText: "All 3",
    });

    const rows = screen.getAllByRole("row");
    expect(rows).toHaveLength(6);
    expect(within(rows[5]).getByText("From AMS")).toBeInTheDocument();
    // The totals sit under the column headings.
    expect(within(rows[1]).getByText("All 3")).toBeInTheDocument();
    expect(within(rows[1]).getByLabelText("14 sealed in all")).toHaveTextContent("14");
    expect(within(rows[2]).getByText("LOW · ≤2")).toBeInTheDocument();
    expect(within(rows[3]).getByText("Alert off")).toBeInTheDocument();
    expect(within(rows[3]).getByText("By hand")).toBeInTheDocument();
    expect(within(rows[3]).getByText("—")).toBeInTheDocument();
    expect(within(rows[4]).getByText("OK")).toBeInTheDocument();
    expect(within(rows[2]).getByText("about 1120 g")).toBeInTheDocument();
  });

  it("says in the table when a product's grams are unknown", () => {
    render(InventoryTable, {
      items: [summary({ available_unknown: true })],
      totals: TOTALS,
      countText: "All 1",
    });

    expect(screen.getByRole("columnheader", { name: "Available" })).toBeInTheDocument();
    expect(within(screen.getAllByRole("row")[2]).getByText("unknown")).toBeInTheDocument();
  });
});

describe("spools", () => {
  it("lists spools with checkboxes for editors", async () => {
    const ontoggle = vi.fn();
    render(SpoolTable, {
      spools: [
        spoolRow({ remaining_pct: 10 }),
        spoolRow({ id: 2, state: "sealed", placeholder: true, location: null, opened_at: null }),
        spoolRow({ id: 3, remaining_pct: null }),
      ],
      selected: new Set([2]),
      ontoggle,
    });

    expect(screen.getByRole("link", { name: /Black PLA Basic #1/ })).toHaveAttribute(
      "href",
      "/spools/1",
    );
    expect(screen.getByText("10%")).toHaveClass("low");
    expect(screen.getByText(/no tag yet/)).toBeInTheDocument();
    expect(screen.getByText("Not seen by the AMS")).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Select spool 2" })).toBeChecked();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select spool 1" }));
    expect(ontoggle).toHaveBeenCalledWith(1);
  });

  it("shows where a spool is loaded in the AMS", () => {
    const loaded = { printer_id: 1, printer_name: "P1S", ams_index: 0, tray_index: 1 };
    render(SpoolTable, {
      spools: [
        spoolRow({ id: 1, ams_slot: loaded }),
        spoolRow({ id: 2, location: null, ams_slot: loaded }),
        spoolRow({ id: 3, location: null }),
      ],
      selected: null,
    });

    const rows = screen.getAllByRole("row").slice(1);
    expect(rows[0]).toHaveTextContent(/Shelf A\s*AMS 1, slot 2 on P1S/);
    expect(rows[1]).toHaveTextContent("AMS 1, slot 2 on P1S");
    expect(rows[1]).not.toHaveTextContent("—AMS");
    expect(rows[2]).toHaveTextContent("—");
  });

  it("says on the spool page where it is loaded", () => {
    const slot = { printer_id: 1, printer_name: "P1S", ams_index: 0, tray_index: 3 };
    render(WhereNotes, { spool: spoolDetail({ ams_slot: slot }), canEdit: false, onsave: vi.fn() });

    expect(screen.getByText("Loaded in AMS 1, slot 4 on P1S")).toBeInTheDocument();
  });

  it("follows the spool when another one is shown", async () => {
    const slot = { printer_id: 1, printer_name: "P1S", ams_index: 0, tray_index: 0 };
    const { rerender } = render(WhereNotes, {
      spool: spoolDetail({ location: null, notes: null }),
      canEdit: true,
      onsave: vi.fn(),
    });
    expect(screen.getByLabelText("Location")).toHaveValue("");
    expect(screen.queryByText(/Loaded in/)).toBeNull();

    await rerender({
      spool: spoolDetail({ id: 2, location: "Dry box", notes: "x", ams_slot: slot }),
    });

    expect(screen.getByLabelText("Location")).toHaveValue("Dry box");
    expect(screen.getByLabelText("Notes")).toHaveValue("x");
    expect(screen.getByText("Loaded in AMS 1, slot 1 on P1S")).toBeInTheDocument();

    await rerender({ spool: spoolDetail({ id: 3, location: null }), canEdit: false });
    expect(screen.getByText("—")).toBeInTheDocument();
  });

  it("updates rows when the spools change", async () => {
    const slot = { printer_id: 1, printer_name: "P1S", ams_index: 0, tray_index: 0 };
    const { rerender } = render(SpoolTable, {
      spools: [spoolRow({ location: null })],
      selected: new Set<number>(),
      ontoggle: vi.fn(),
    });
    expect(screen.getByRole("row", { name: /Black PLA/ })).toHaveTextContent("—");

    await rerender({
      spools: [spoolRow({ location: "Shelf B", placeholder: true, ams_slot: slot })],
      selected: new Set([1]),
    });

    const row = screen.getAllByRole("row")[1];
    expect(row).toHaveTextContent(/Shelf B\s*AMS 1, slot 1 on P1S/);
    expect(row).toHaveTextContent(/no tag yet/);
    expect(within(row).getByRole("checkbox")).toBeChecked();
  });

  it("has no checkboxes for viewers", () => {
    render(SpoolTable, { spools: [spoolRow()], selected: null });

    expect(screen.queryByRole("checkbox")).toBeNull();
  });

  it("moves the selection to a typed location, or clears it", async () => {
    const onmove = vi.fn();
    const onclear = vi.fn();
    render(MoveBar, { count: 2, locations: ["Dry box"], busy: false, onmove, onclear });

    expect(screen.getByText("2 spools selected")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Move" }));
    expect(onmove).toHaveBeenLastCalledWith(null);
    await userEvent.type(screen.getByLabelText("Move to"), " Shelf C ");
    await userEvent.click(screen.getByRole("button", { name: "Move" }));
    expect(onmove).toHaveBeenLastCalledWith("Shelf C");
    await userEvent.click(screen.getByRole("button", { name: "Clear" }));
    expect(onclear).toHaveBeenCalledOnce();
  });
});

describe("spool detail", () => {
  it("offers the actions for the state", async () => {
    const onaction = vi.fn();
    render(ActionCard, { state: "sealed", busy: false, message: "Recorded.", onaction });

    expect(screen.getByRole("status")).toHaveTextContent("Recorded.");
    await userEvent.click(screen.getByRole("button", { name: "Mark opened" }));
    expect(onaction).toHaveBeenCalledWith("opened");
  });

  it("shows the history with undo and undone events struck through", async () => {
    const onundo = vi.fn();
    const opened = event({
      id: "e2",
      type: "opened",
      reverted_by: "e3",
      can_undo: false,
      flagged: true,
    });
    render(History, {
      props: {
        events: [
          event({
            id: "e3",
            type: "revert",
            reverts: "e2",
            username: "frank",
            device_name: null,
            can_undo: false,
          }),
          event({ id: "e4", type: "revert", reverts: "gone", can_undo: false }),
          opened,
          event(),
        ],
        canUndo: true,
        busy: false,
        onundo,
      },
    });

    expect(screen.getByText("Undid “Opened”")).toBeInTheDocument();
    expect(screen.getByText("Undo", { selector: "strong" })).toBeInTheDocument();
    expect(screen.getByText("Opened")).toHaveClass("struck");
    expect(screen.getByText("Flagged")).toBeInTheDocument();
    expect(screen.getByText(/frank \(web\)/)).toBeInTheDocument();
    const undo = screen.getAllByRole("button", { name: /^Undo Received/ });
    expect(undo).toHaveLength(1);
    await userEvent.click(undo[0]);
    expect(onundo).toHaveBeenCalledWith(expect.objectContaining({ id: "e1" }));
  });

  it("hides undo from viewers and says when there are no events", () => {
    const { rerender } = render(History, {
      props: { events: [event()], canUndo: false, busy: false, onundo: vi.fn() },
    });
    expect(screen.queryByRole("button")).toBeNull();
    rerender({ events: [] });
    expect(screen.getByText("No events.")).toBeInTheDocument();
  });

  it("shows the AMS's remaining %", () => {
    const { rerender } = render(LeftOnSpool, { spool: spoolDetail({ remaining_pct: 62 }) });
    expect(screen.getByText("62%")).toBeInTheDocument();

    rerender({ spool: spoolDetail({ remaining_pct: 12 }) });
    expect(screen.getByText(/Nearly out \(at or below 15%\)/)).toBeInTheDocument();

    rerender({ spool: spoolDetail({ remaining_pct: null }) });
    expect(screen.getByText(/Not seen by the AMS yet/)).toBeInTheDocument();
  });

  it("saves location and notes", async () => {
    const onsave = vi.fn().mockResolvedValue(undefined);
    render(WhereNotes, { spool: spoolDetail(), canEdit: true, onsave });

    const save = screen.getByRole("button", { name: "Save notes" });
    expect(save).toBeDisabled();
    await userEvent.clear(screen.getByLabelText("Location"));
    await userEvent.type(screen.getByLabelText("Location"), "Dry box ");
    await userEvent.clear(screen.getByLabelText("Notes"));
    await userEvent.click(save);

    expect(onsave).toHaveBeenCalledWith({ location: "Dry box", notes: null });
    expect(await screen.findByRole("status")).toHaveTextContent("Saved");
  });

  it("reports a failed save", async () => {
    const onsave = vi.fn().mockRejectedValue(new Error("nope"));
    render(WhereNotes, { spool: spoolDetail(), canEdit: true, onsave });

    await userEvent.type(screen.getByLabelText("Notes"), "!");
    await userEvent.click(screen.getByRole("button", { name: "Save notes" }));

    expect(await screen.findByRole("status")).toHaveTextContent("Something went wrong");
  });

  it("shows location and notes read-only to viewers", () => {
    render(WhereNotes, { spool: spoolDetail({ notes: null }), canEdit: false, onsave: vi.fn() });

    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.getByText("Shelf A")).toBeInTheDocument();
    expect(screen.getByText("—")).toBeInTheDocument();
  });

  it("shows tag data and both tag slots", () => {
    const { rerender } = render(TagData, { tags: [tag()] });
    expect(screen.getByText("PLA Basic")).toBeInTheDocument();
    expect(screen.getByText("not scanned yet")).toBeInTheDocument();
    expect(screen.queryByText("A1B2C3D4")).toBeNull();

    rerender({ tags: [tag({ decoded: null })] });
    expect(screen.getByText("The tag could not be decoded.")).toBeInTheDocument();

    rerender({ tags: [] });
    expect(screen.getByText(/No tag scanned yet/)).toBeInTheDocument();
  });
});

describe("products", () => {
  const editing = { save: vi.fn(), revert: vi.fn(), status: () => undefined };

  /** Expands a product's row in the list and returns its detail. */
  async function expandRow(name: string): Promise<HTMLElement> {
    const header = screen.getByRole("button", { name: new RegExp(`^${name}`) });
    await userEvent.click(header);
    return document.getElementById(header.getAttribute("aria-controls")!)!;
  }

  it("edits names and settings, and flags bad values", async () => {
    const items = [
      summary(),
      summary({ product: product({ id: 2, display_name: "Gray PETG", provisional: true }) }),
    ];
    const drafts = $state(Object.fromEntries(items.map((i) => [i.product.id, draftOf(i.product)])));
    render(ProductList, { items, drafts, editing });

    let detail = await expandRow("Black PLA Basic");
    const name = within(detail).getByLabelText(/Display name for/);
    await userEvent.clear(name);
    expect(drafts[1].display_name).toBe("");
    expect(await within(detail).findByText("Enter a name.")).toBeInTheDocument();
    await userEvent.type(name, "Black PLA Basic");

    const threshold = within(detail).getByLabelText(/Low-stock threshold for/);
    await userEvent.clear(threshold);
    await userEvent.type(threshold, "0");
    expect(drafts[1].low_stock_threshold).toBe(0);
    expect(threshold).toHaveAccessibleDescription(/0 turns the low-stock alert off/);
    expect(within(detail).getByText("From tag")).toBeInTheDocument();

    detail = await expandRow("Gray PETG");
    expect(within(detail).getByText("Added by hand")).toBeInTheDocument();
  });

  it("is read-only for viewers", async () => {
    render(ProductList, {
      items: [
        summary(),
        summary({ product: product({ id: 2, display_name: "Gray PETG", low_stock_threshold: 0 }) }),
      ],
      drafts: null,
    });

    let detail = await expandRow("Black PLA Basic");
    expect(within(detail).getByText("15%")).toBeInTheDocument();
    detail = await expandRow("Gray PETG");
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(within(detail).getByText("off")).toBeInTheDocument();
    expect(within(detail).getByText("15%")).toBeInTheDocument();
  });
});
