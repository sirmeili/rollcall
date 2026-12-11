import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "#lib/api/client.ts";
import type { Role } from "#lib/roles.ts";
import { me, product, spoolDetail, summary } from "../test/fixtures.ts";
import { open, valueOf } from "../test/products-list-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "1" } as Record<string, string>, url: new URL("https://localhost/") },
}));
vi.mock("$app/state", () => ({ page: nav.page }));

const stock = vi.hoisted(() => ({
  getInventory: vi.fn(),
  getSpool: vi.fn(),
  updateSpool: vi.fn(),
  updateProduct: vi.fn(),
}));
vi.mock("#lib/api/stock.ts", () => stock);

const { session } = await import("#lib/auth/session.svelte.ts");
const SpoolPage = (await import("./spools/[id]/+page.svelte")).default;
const ProductsPage = (await import("./products/+page.svelte")).default;

function signedInAs(role: Role, currency = "USD"): void {
  session.user = me(role, { currency });
  session.loaded = true;
}

const OWN = { spool_price_minor: 1450, price_minor: 1450, price_source: "spool" } as const;
const DEFAULT = {
  product: product({ default_price_minor: 1999 }),
  spool_price_minor: null,
  price_minor: 1999,
  price_source: "default",
} as const;
const NONE = { spool_price_minor: null, price_minor: null, price_source: null } as const;

function priceCard() {
  return within(screen.getByRole("region", { name: "Price" }));
}

beforeEach(() => {
  nav.page.params = { id: "1" };
  signedInAs("editor");
});
afterEach(() => vi.resetAllMocks());

describe("Spool price on Spool detail", () => {
  it("shows a spool's own price, saying it is its own", async () => {
    signedInAs("viewer");
    stock.getSpool.mockResolvedValue(spoolDetail(OWN));
    render(SpoolPage);

    await screen.findByRole("region", { name: "Price" });
    expect(priceCard().getByText("$14.50")).toBeInTheDocument();
    expect(priceCard().getByText("This spool's own price")).toBeInTheDocument();
  });

  it("shows the product's default price when the spool has none of its own", async () => {
    signedInAs("viewer");
    stock.getSpool.mockResolvedValue(spoolDetail(DEFAULT));
    render(SpoolPage);

    await screen.findByRole("region", { name: "Price" });
    expect(priceCard().getByText("$19.99")).toBeInTheDocument();
    expect(priceCard().getByText("The product's default price")).toBeInTheDocument();
  });

  it("shows no price, never $0, when neither is set", async () => {
    signedInAs("viewer");
    stock.getSpool.mockResolvedValue(spoolDetail(NONE));
    render(SpoolPage);

    await screen.findByRole("region", { name: "Price" });
    expect(priceCard().getByText("No price")).toBeInTheDocument();
    expect(priceCard().queryByText(/\$0/)).toBeNull();
  });

  it("shows prices in the household's currency", async () => {
    signedInAs("viewer", "EUR");
    stock.getSpool.mockResolvedValue(spoolDetail(OWN));
    render(SpoolPage);

    await screen.findByRole("region", { name: "Price" });
    expect(priceCard().getByText("€14.50")).toBeInTheDocument();
  });

  it("gives a Viewer no price field", async () => {
    signedInAs("viewer");
    stock.getSpool.mockResolvedValue(spoolDetail(OWN));
    render(SpoolPage);

    await screen.findByRole("region", { name: "Price" });
    expect(priceCard().queryByRole("textbox")).toBeNull();
    expect(priceCard().queryByRole("button")).toBeNull();
  });

  it("lets an Editor set the spool price", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail(DEFAULT));
    stock.updateSpool.mockResolvedValue(spoolDetail(OWN));
    render(SpoolPage);

    const field = await screen.findByLabelText("Spool price ($)");
    expect(field).toHaveValue("");
    expect(field).toHaveAttribute("placeholder", "19.99 (default)");
    await userEvent.type(field, "14.5");
    await userEvent.click(priceCard().getByRole("button", { name: "Save price" }));

    expect(stock.updateSpool).toHaveBeenCalledWith(1, { spool_price_minor: 1450 });
    expect(await priceCard().findByText("Saved price")).toBeInTheDocument();
    expect(priceCard().getByText("This spool's own price")).toBeInTheDocument();
    expect(priceCard().getByLabelText("Spool price ($)")).toHaveValue("14.50");
  });

  it("lets an Editor clear the spool price, going back to the default", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail(OWN));
    stock.updateSpool.mockResolvedValue(spoolDetail(DEFAULT));
    render(SpoolPage);

    expect(await screen.findByLabelText("Spool price ($)")).toHaveValue("14.50");
    await userEvent.click(priceCard().getByRole("button", { name: "Use the default price" }));

    expect(stock.updateSpool).toHaveBeenCalledWith(1, { spool_price_minor: null });
    expect(await priceCard().findByText("The product's default price")).toBeInTheDocument();
  });

  it("offers no clearing for a spool without its own price", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail(NONE));
    render(SpoolPage);

    const field = await screen.findByLabelText("Spool price ($)");
    expect(field).toHaveAttribute("placeholder", "none");
    expect(priceCard().queryByRole("button", { name: "Use the default price" })).toBeNull();
    expect(priceCard().getByRole("button", { name: "Save price" })).toBeDisabled();
  });

  it("refuses a price that is not an amount", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail(NONE));
    render(SpoolPage);

    await userEvent.type(await screen.findByLabelText("Spool price ($)"), "12.345");

    expect(priceCard().getByText("Enter an amount like 24.99.")).toBeInTheDocument();
    expect(priceCard().getByRole("button", { name: "Save price" })).toBeDisabled();
  });

  it("takes whole amounts in a currency with no minor units", async () => {
    signedInAs("editor", "JPY");
    stock.getSpool.mockResolvedValue(spoolDetail(NONE));
    stock.updateSpool.mockResolvedValue(spoolDetail(NONE));
    render(SpoolPage);

    const field = await screen.findByLabelText("Spool price (¥)");
    await userEvent.type(field, "2500");
    await userEvent.click(priceCard().getByRole("button", { name: "Save price" }));

    expect(stock.updateSpool).toHaveBeenCalledWith(1, { spool_price_minor: 2500 });
  });

  it("shows why a price could not be saved", async () => {
    stock.getSpool.mockResolvedValue(spoolDetail(NONE));
    stock.updateSpool.mockRejectedValue(new ApiError(403, "requires the editor role"));
    render(SpoolPage);

    await userEvent.type(await screen.findByLabelText("Spool price ($)"), "20");
    await userEvent.click(priceCard().getByRole("button", { name: "Save price" }));

    expect(await priceCard().findByText("Your role cannot do that.")).toBeInTheDocument();
  });
});

describe("Default price on Products", () => {
  const PRICED = summary({ product: product({ default_price_minor: 1999 }) });

  it("lets an Editor set a product's default price", async () => {
    stock.getInventory.mockResolvedValue([summary()]);
    stock.updateProduct.mockResolvedValue(product());
    render(ProductsPage);
    await open("Black PLA Basic");

    const field = await screen.findByLabelText("Default price ($) for Black PLA Basic");
    expect(field).toHaveValue("");
    await userEvent.type(field, "24.99");
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(1, { default_price_minor: 2499 });
  });

  it("lets an Editor clear a product's default price", async () => {
    stock.getInventory.mockResolvedValue([PRICED]);
    stock.updateProduct.mockResolvedValue(product());
    render(ProductsPage);
    await open("Black PLA Basic");

    const field = await screen.findByLabelText("Default price ($) for Black PLA Basic");
    expect(field).toHaveValue("19.99");
    await userEvent.clear(field);
    await userEvent.tab();

    expect(stock.updateProduct).toHaveBeenCalledExactlyOnceWith(1, { default_price_minor: null });
  });

  it("leaves an unchanged default price out of the save", async () => {
    stock.getInventory.mockResolvedValue([PRICED]);
    stock.updateProduct.mockResolvedValue(product());
    render(ProductsPage);
    await open("Black PLA Basic");

    const field = await screen.findByLabelText("Default price ($) for Black PLA Basic");
    await userEvent.clear(field);
    await userEvent.type(field, "19.99");
    await userEvent.tab();
    expect(stock.updateProduct).not.toHaveBeenCalled();
  });

  it("blocks saving a default price that is not an amount", async () => {
    stock.getInventory.mockResolvedValue([summary()]);
    render(ProductsPage);
    await open("Black PLA Basic");

    await userEvent.type(await screen.findByLabelText(/Default price/), "abc");

    expect(screen.getByText("Default price: an amount like 24.99.")).toBeInTheDocument();
    await userEvent.tab();
    expect(stock.updateProduct).not.toHaveBeenCalled();
  });

  it("shows Viewers the default price, read-only", async () => {
    signedInAs("viewer");
    stock.getInventory.mockResolvedValue([PRICED, summary({ product: product({ id: 2 }) })]);
    render(ProductsPage);

    const [priced] = await screen.findAllByRole("button", { name: /^Black PLA Basic/ });
    await userEvent.click(priced);
    const detail = document.getElementById(priced.getAttribute("aria-controls")!)!;
    expect(valueOf(detail, "Default price ($)")).toHaveTextContent(/^\$19\.99$/);
    expect(within(detail).queryByLabelText(/Default price/)).toBeNull();
  });
});
