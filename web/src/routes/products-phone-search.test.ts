import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
  }),
});
const WHITE = summary({
  product: product({
    id: 2,
    display_name: "Jade White PETG",
    filament_type: "PETG",
    color_rgba: "F5F5F0FF",
  }),
});
const RED = summary({
  product: product({
    id: 3,
    display_name: "Scarlet Red",
    filament_type: "PLA",
    color_rgba: "C12E1FFF",
  }),
});

beforeEach(() => {
  viewport().phone = true;
  session.user = me("viewer", { currency: "USD" });
  session.loaded = true;
  stock.getInventory.mockResolvedValue([BLACK, WHITE, RED]);
  catalogApi.getCatalog.mockResolvedValue({ lines: [], store_address: null });
});

afterEach(() => {
  viewport().phone = false;
  vi.resetAllMocks();
});

const NAMES = ["Black PLA Basic", "Jade White PETG", "Scarlet Red"];

/** The names of the products listed, in order. */
function listed(): string[] {
  const list = screen.queryByRole("list", { name: "Products" });
  if (!list) return [];
  return within(list)
    .getAllByRole("listitem")
    .map((row) => NAMES.find((name) => row.textContent?.includes(name)) ?? "?");
}

/** Types into the search box, once the products are listed. */
async function search(text: string): Promise<void> {
  const box = await screen.findByRole("searchbox", { name: "Search name or color" });
  await userEvent.type(box, text);
}

describe("Searching Products on a phone", () => {
  it("shows a search box above the list", async () => {
    render(ProductsPage);

    const search = await screen.findByRole("searchbox", { name: "Search name or color" });
    expect(search).toHaveAttribute("placeholder", "Search name or color");
    const list = screen.getByRole("list", { name: "Products" });
    expect(search.compareDocumentPosition(list) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("filters on the display name as you type, ignoring case, in the list's order", async () => {
    render(ProductsPage);
    await screen.findByRole("list", { name: "Products" });
    expect(listed()).toEqual(["Black PLA Basic", "Jade White PETG", "Scarlet Red"]);

    await search("b");
    expect(listed()).toEqual(["Black PLA Basic"]);
  });

  it("keeps the list's order for several matches", async () => {
    render(ProductsPage);

    await search("E");
    expect(listed()).toEqual(["Jade White PETG", "Scarlet Red"]);
  });

  it("filters on the filament type", async () => {
    render(ProductsPage);

    await search("petg");
    expect(listed()).toEqual(["Jade White PETG"]);
  });

  it("filters on the filament type a name does not mention", async () => {
    render(ProductsPage);

    await search("pla");
    expect(listed()).toEqual(["Black PLA Basic", "Scarlet Red"]);
  });

  it("filters on the hex color without a #", async () => {
    render(ProductsPage);

    await search("c12e");
    expect(listed()).toEqual(["Scarlet Red"]);
  });

  it("filters on the hex color with a #", async () => {
    render(ProductsPage);

    await search("#F5F5F0");
    expect(listed()).toEqual(["Jade White PETG"]);
  });

  it("says when no products match, instead of an empty list", async () => {
    render(ProductsPage);

    await search("teal");
    expect(screen.getByText("No products match.")).toBeInTheDocument();
    expect(screen.queryByRole("list", { name: "Products" })).toBeNull();
  });

  it("lists the products again when the search is cleared", async () => {
    render(ProductsPage);

    await search("teal");
    await userEvent.clear(screen.getByRole("searchbox", { name: "Search name or color" }));
    expect(listed()).toEqual(["Black PLA Basic", "Jade White PETG", "Scarlet Red"]);
    expect(screen.queryByText("No products match.")).toBeNull();
  });

  it("shows no search box wider than a phone", async () => {
    viewport().phone = false;
    render(ProductsPage);

    await screen.findByRole("table");
    expect(screen.queryByRole("searchbox")).toBeNull();
  });
});
