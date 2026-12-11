import { render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "#lib/api/client.ts";
import type { Product, ProductSummary } from "#lib/api/types.ts";
import { me, product, summary } from "../test/fixtures.ts";
import { open } from "../test/products-list-fixtures.ts";

const stock = vi.hoisted(() => ({ getInventory: vi.fn(), updateProduct: vi.fn() }));
vi.mock("#lib/api/stock.ts", () => stock);

const { session } = await import("#lib/auth/session.svelte.ts");
const ProductsPage = (await import("./products/+page.svelte")).default;

const BLACK = summary();
const GRAY = summary({
  product: product({ id: 2, display_name: "Gray PETG", filament_type: "PETG" }),
  low_stock: false,
  open_spools: [],
});

/** The list item of the expanded product whose name field holds this value. */
function row(name: string) {
  return within(screen.getByDisplayValue(name).closest("li") as HTMLElement);
}

/** The server's products: a save changes them, and the inventory reads them. */
let saved: Map<number, ProductSummary>;

/** The server's answer: the product with the changes applied. */
function answers(base: Product, changes: Partial<Product>): Product {
  return { ...base, ...changes };
}

/** Holds the next save until `answer` is called; the server then saves what was sent. */
function holdNextSave(): { answer: () => void } {
  const held = { answer: () => {} };
  stock.updateProduct.mockImplementationOnce(
    (id: number, changes: Partial<Product>) =>
      new Promise<Product>((done) => {
        held.answer = () => {
          const item = saved.get(id) as ProductSummary;
          const next = answers(item.product, changes);
          saved.set(id, { ...item, product: next });
          done(next);
        };
      }),
  );
  return held;
}

beforeEach(() => {
  session.user = me("editor");
  session.loaded = true;
  saved = new Map([
    [1, BLACK],
    [2, GRAY],
  ]);
  stock.getInventory.mockImplementation(async () => [...saved.values()]);
  stock.updateProduct.mockImplementation(async (id: number, changes: Partial<Product>) => {
    const item = saved.get(id) as ProductSummary;
    const next = answers(item.product, changes);
    saved.set(id, { ...item, product: next });
    return next;
  });
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

describe("Products page, saving a row when a field is left", () => {
  it("saves the row when a changed field is left", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const pct = await screen.findByLabelText(/Nearly-out % for Gray PETG/);
    await userEvent.clear(pct);
    await userEvent.type(pct, "25");
    expect(stock.updateProduct).not.toHaveBeenCalled();
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(2, { nearly_out_pct: 25 });
    expect(await row("Gray PETG").findByRole("status")).toHaveTextContent("Saved");
  });

  it("saves the row on Enter and keeps focus in the field", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " HF{Enter}");

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(2, {
      display_name: "Gray PETG HF",
    });
    expect(name).toHaveFocus();
  });

  it("sends nothing when a field is left unchanged", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const pct = await screen.findByLabelText(/Nearly-out % for Gray PETG/);
    await userEvent.click(pct);
    await userEvent.tab();
    await userEvent.clear(pct);
    await userEvent.type(pct, "15");
    await userEvent.tab();

    expect(stock.updateProduct).not.toHaveBeenCalled();
    expect(row("Gray PETG").getByRole("status")).toHaveTextContent("");
  });

  it("sends every changed field on the row in one request", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const price = await screen.findByLabelText(/Default price .* for Gray PETG/);
    await userEvent.type(price, "abc");
    await userEvent.tab();
    const name = screen.getByDisplayValue("Gray PETG");
    await userEvent.type(name, " HF");
    await userEvent.tab();
    expect(stock.updateProduct).not.toHaveBeenCalled();
    await userEvent.clear(price);
    await userEvent.type(price, "21.50");
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(2, {
      display_name: "Gray PETG HF",
      default_price_minor: 2150,
    });
  });

  it("keeps an invalid value as typed, marks its field and saves nothing", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    const price = screen.getByLabelText(/Default price .* for Gray PETG/);
    await userEvent.type(name, " HF");
    await userEvent.type(price, "abc");
    stock.updateProduct.mockClear();
    await userEvent.tab();

    expect(stock.updateProduct).not.toHaveBeenCalled();
    expect(price).toHaveValue("abc");
    expect(price).toHaveAttribute("aria-invalid", "true");
    expect(name).toHaveAttribute("aria-invalid", "false");
    expect(row("Gray PETG HF").getByRole("status")).toHaveTextContent(
      "Default price: an amount like 24.99.",
    );
  });

  it("holds Nearly out below the saved Almost gone, then saves both once Almost gone is fixed", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const nearly = await screen.findByLabelText(/Nearly-out % for Gray PETG/);
    const almost = screen.getByLabelText(/Almost-gone % for Gray PETG/);
    await userEvent.clear(nearly);
    await userEvent.type(nearly, "4");
    await userEvent.tab();

    expect(stock.updateProduct).not.toHaveBeenCalled();
    expect(almost).toHaveAttribute("aria-invalid", "true");
    expect(row("Gray PETG").getByRole("status")).toHaveTextContent(
      "Almost gone: lower than Nearly out, or 0 for off.",
    );

    await userEvent.clear(almost);
    await userEvent.type(almost, "2");
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(2, {
      nearly_out_pct: 4,
      almost_gone_pct: 2,
    });
  });

  it("keeps a refused value, says why, and retries when a field is left again", async () => {
    stock.updateProduct.mockRejectedValueOnce(new ApiError(422, "too long"));
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " v2");
    const other = screen.getByLabelText(/Nearly-out % for Gray PETG/);
    await userEvent.click(other);

    expect(await row("Gray PETG v2").findByText("Not saved. too long.")).toBeInTheDocument();
    expect(name).toHaveValue("Gray PETG v2");
    expect(other).toHaveFocus();

    await userEvent.click(name);
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledTimes(2);
    expect(stock.updateProduct).toHaveBeenLastCalledWith(2, { display_name: "Gray PETG v2" });
    expect(await row("Gray PETG v2").findByRole("status")).toHaveTextContent("Saved");
  });

  it("shows Saving… while the save is in flight, then Saved for a few seconds", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    let answer: (saved: Product) => void = () => {};
    stock.updateProduct.mockReturnValueOnce(new Promise<Product>((done) => (answer = done)));
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " HF{Enter}");
    const status = row("Gray PETG HF").getByRole("status");
    expect(status).toHaveTextContent("Saving…");

    answer(answers(GRAY.product, { display_name: "Gray PETG HF" }));
    await waitFor(() => expect(status).toHaveTextContent("Saved"));
    await vi.advanceTimersByTimeAsync(2900);
    expect(status).toHaveTextContent("Saved");
    await vi.advanceTimersByTimeAsync(200);
    expect(status).toHaveTextContent("");
  });

  it("refreshes the flags after a save and keeps another row's unsaved text", async () => {
    // Black PLA Basic's saves are refused, so its typed name stays unsaved.
    const save = stock.updateProduct.getMockImplementation()!;
    stock.updateProduct.mockImplementation(async (id: number, changes: Partial<Product>) => {
      if (id === 1) throw new ApiError(422, "too long");
      return save(id, changes);
    });
    render(ProductsPage);

    await open("Black PLA Basic");
    const blackName = screen.getByDisplayValue("Black PLA Basic");
    await userEvent.type(blackName, " v2{Enter}");
    expect(await row("Black PLA Basic v2").findByText("Not saved. too long.")).toBeInTheDocument();
    await open("Gray PETG");
    const low = screen.getByLabelText(/Low-stock threshold for Gray PETG/);
    // Someone else changed Black PLA Basic's nearly-out % meanwhile.
    saved.set(1, summary({ product: product({ nearly_out_pct: 20 }) }));
    await userEvent.clear(low);
    await userEvent.type(low, "0");
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenLastCalledWith(2, { low_stock_threshold: 0 });
    expect(stock.updateProduct.mock.calls.filter(([id]) => id === 2)).toHaveLength(1);
    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(2));
    expect(low).toHaveValue(0);
    await open("Black PLA Basic");
    await waitFor(() =>
      expect(screen.getByLabelText(/Nearly-out % for Black PLA Basic/)).toHaveValue(20),
    );
    expect(screen.getByLabelText(/Display name for/)).toHaveValue("Black PLA Basic v2");
  });

  it("keeps text typed in the row while its save was in flight", async () => {
    let answer: (saved: Product) => void = () => {};
    stock.updateProduct.mockReturnValueOnce(new Promise<Product>((done) => (answer = done)));
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    const low = screen.getByLabelText(/Low-stock threshold for Gray PETG/);
    await userEvent.type(name, " HF{Enter}");
    await userEvent.type(name, " spare");
    answer(answers(GRAY.product, { display_name: "Gray PETG HF" }));

    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(2));
    expect(name).toHaveValue("Gray PETG HF spare");
    expect(low).toHaveValue(2);
  });

  it("says when the products could not be re-read after a save", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const low = await screen.findByLabelText(/Low-stock threshold for Gray PETG/);
    stock.getInventory.mockRejectedValueOnce(new ApiError(0, "down"));
    await userEvent.type(low, "0{Enter}");

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Could not re-read the products. Cannot reach the server.",
    );
    expect(row("Gray PETG").getByRole("status")).toHaveTextContent("Saved");
  });

  it("keeps a newer re-read over an older one that answers late", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const low = await screen.findByLabelText(/Low-stock threshold for Gray PETG/);
    const stale = [...saved.values()];
    let late: (items: ProductSummary[]) => void = () => {};
    stock.getInventory.mockImplementationOnce(
      () => new Promise<ProductSummary[]>((done) => (late = done)),
    );
    await userEvent.type(low, "0{Enter}");
    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(2));

    // Someone else changed Black PLA Basic's nearly-out % before the second save's re-read.
    saved.set(1, summary({ product: product({ nearly_out_pct: 20 }) }));
    await userEvent.type(low, "{Backspace}3{Enter}");
    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(3));
    await open("Black PLA Basic");
    const nearly = screen.getByLabelText(/Nearly-out % for Black PLA Basic/);
    await waitFor(() => expect(nearly).toHaveValue(20));

    late(stale);
    await new Promise((settled) => setTimeout(settled, 20));
    expect(nearly).toHaveValue(20);
  });

  it("says nothing when an older re-read fails after a newer one worked", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const low = await screen.findByLabelText(/Low-stock threshold for Gray PETG/);
    let fail: (error: Error) => void = () => {};
    stock.getInventory.mockImplementationOnce(
      () => new Promise<ProductSummary[]>((_, reject) => (fail = reject)),
    );
    await userEvent.type(low, "0{Enter}");
    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(2));
    await userEvent.type(low, "{Backspace}3{Enter}");
    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(3));

    fail(new ApiError(0, "down"));
    await new Promise((settled) => setTimeout(settled, 20));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("has no page-wide Save changes button or count of changed products", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " HF");

    expect(screen.queryByRole("button", { name: "Save changes" })).toBeNull();
    expect(screen.queryByText(/products? changed/)).toBeNull();
  });
});

describe("Products page, Escape in a field", () => {
  it("puts back the field's saved value and sends nothing, then or on leaving", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const pct = await screen.findByLabelText(/Nearly-out % for Gray PETG/);
    await userEvent.clear(pct);
    await userEvent.type(pct, "25{Escape}");
    expect(pct).toHaveValue(15);
    await userEvent.tab();

    expect(stock.updateProduct).not.toHaveBeenCalled();
    expect(row("Gray PETG").getByRole("status")).toHaveTextContent("");
  });

  it("clears the row's error when it puts back the invalid field", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const price = await screen.findByLabelText(/Default price .* for Gray PETG/);
    await userEvent.type(price, "abc");
    await userEvent.tab();
    expect(row("Gray PETG").getByRole("status")).toHaveTextContent(
      "Default price: an amount like 24.99.",
    );

    await userEvent.type(price, "{Escape}");

    expect(price).toHaveValue("");
    expect(price).toHaveAttribute("aria-invalid", "false");
    expect(row("Gray PETG").getByRole("status")).toHaveTextContent("");
    expect(stock.updateProduct).not.toHaveBeenCalled();
  });

  it("leaves the row's other changed fields as typed", async () => {
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    const low = screen.getByLabelText(/Low-stock threshold for Gray PETG/);
    await userEvent.type(name, " HF");
    await userEvent.clear(low);
    await userEvent.type(low, "7{Escape}");

    expect(low).toHaveValue(2);
    expect(name).toHaveValue("Gray PETG HF");
    await userEvent.tab();
    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(2, {
      display_name: "Gray PETG HF",
    });
  });

  it("puts back the value being sent while the row's save is in flight, never undoing it", async () => {
    const first = holdNextSave();
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " HF{Enter} spare{Escape}");
    expect(name).toHaveValue("Gray PETG HF");

    first.answer();
    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(2));
    await userEvent.tab();

    expect(name).toHaveValue("Gray PETG HF");
    expect(stock.updateProduct).toHaveBeenCalledOnce();
  });

  it("puts back the server's value after a refused save, and clears the error", async () => {
    stock.updateProduct.mockRejectedValueOnce(new ApiError(422, "too long"));
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " v2{Enter}");
    expect(await row("Gray PETG v2").findByText("Not saved. too long.")).toBeInTheDocument();
    await userEvent.type(name, "{Escape}");

    expect(name).toHaveValue("Gray PETG");
    expect(row("Gray PETG").getByRole("status")).toHaveTextContent("");
    expect(stock.updateProduct).toHaveBeenCalledOnce();
  });
});

describe("Products page, a refused save", () => {
  it("clears the error once the row is typed back to its saved values and left", async () => {
    stock.updateProduct.mockRejectedValueOnce(new ApiError(422, "too long"));
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " v2{Enter}");
    expect(await row("Gray PETG v2").findByText("Not saved. too long.")).toBeInTheDocument();
    await userEvent.type(name, "{Backspace}{Backspace}{Backspace}");
    await userEvent.tab();

    expect(row("Gray PETG").getByRole("status")).toHaveTextContent("");
    expect(stock.updateProduct).toHaveBeenCalledOnce();
  });
});

describe("Products page, one save in flight per row", () => {
  it("sends one follow-up with the latest values when the row is left again during a save", async () => {
    const first = holdNextSave();
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    const low = screen.getByLabelText(/Low-stock threshold for Gray PETG/);
    await userEvent.type(name, " HF{Enter}");
    await userEvent.type(name, " spare{Enter}");
    await userEvent.clear(low);
    await userEvent.type(low, "0");
    await userEvent.tab();
    expect(stock.updateProduct).toHaveBeenCalledOnce();

    first.answer();

    await waitFor(() => expect(stock.updateProduct).toHaveBeenCalledTimes(2));
    expect(stock.updateProduct).toHaveBeenLastCalledWith(2, {
      display_name: "Gray PETG HF spare",
      low_stock_threshold: 0,
    });
    expect(await row("Gray PETG HF spare").findByRole("status")).toHaveTextContent("Saved");
    expect(stock.updateProduct).toHaveBeenCalledTimes(2);
  });

  it("sends no follow-up when the latest values are what the save sent", async () => {
    const first = holdNextSave();
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " HF{Enter}");
    await userEvent.type(name, "{Enter}");
    await userEvent.tab();

    first.answer();

    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(2));
    expect(row("Gray PETG HF").getByRole("status")).toHaveTextContent("Saved");
    expect(stock.updateProduct).toHaveBeenCalledOnce();
  });

  it("sends no follow-up while the row is invalid", async () => {
    const first = holdNextSave();
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    const price = screen.getByLabelText(/Default price .* for Gray PETG/);
    await userEvent.type(name, " HF{Enter}");
    await userEvent.type(price, "abc");
    await userEvent.tab();

    first.answer();

    await waitFor(() => expect(stock.getInventory).toHaveBeenCalledTimes(2));
    expect(stock.updateProduct).toHaveBeenCalledOnce();
    expect(price).toHaveValue("abc");
    expect(row("Gray PETG HF").getByRole("status")).toHaveTextContent(
      "Default price: an amount like 24.99.",
    );
  });

  it("sends a value typed back to the old one during a save", async () => {
    const first = holdNextSave();
    render(ProductsPage);
    await open("Gray PETG");

    const name = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(name, " HF{Enter}");
    await userEvent.type(name, "{Backspace}{Backspace}{Backspace}{Enter}");
    expect(name).toHaveValue("Gray PETG");

    first.answer();

    await waitFor(() => expect(stock.updateProduct).toHaveBeenCalledTimes(2));
    expect(stock.updateProduct).toHaveBeenLastCalledWith(2, { display_name: "Gray PETG" });
  });

  it("doesn't hold up another row's save", async () => {
    holdNextSave();
    render(ProductsPage);
    await open("Gray PETG");

    const gray = await screen.findByDisplayValue("Gray PETG");
    await userEvent.type(gray, " HF{Enter}");
    await open("Black PLA Basic");
    const black = screen.getByDisplayValue("Black PLA Basic");
    await userEvent.type(black, " v2{Enter}");

    expect(stock.updateProduct).toHaveBeenCalledTimes(2);
    expect(stock.updateProduct).toHaveBeenLastCalledWith(1, { display_name: "Black PLA Basic v2" });
    expect(await row("Black PLA Basic v2").findByRole("status")).toHaveTextContent("Saved");
    expect(within(await open("Gray PETG")).getByRole("status")).toHaveTextContent("Saving…");
  });
});
