// Delivery prices on the phone (#380): a New scan in Delivery asks for the spool's price,
// filled in with the default price, and offers it for the rest of the delivery's spools of
// the same filament line. Outside Delivery nothing is asked.
import { cleanup, render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { createRawSnippet } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { browserBridge, setBridge } from "#lib/phone/bridge.ts";
import { saveCurrency, savePairing } from "#lib/phone/pairing-store.ts";
import { fakeBridge, fakeFetch, PAIRING, tagRead, type FakeBridge } from "../test/fake-bridge.ts";
import tags from "../test/tags.json";

const nav = vi.hoisted(() => ({
  page: { url: new URL("https://localhost/scan") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto, beforeNavigate: vi.fn() }));

const { phone } = await import("#lib/phone/phone-state.svelte.ts");
const Layout = (await import("./+layout.svelte")).default;
const ScanPage = (await import("./scan/+page.svelte")).default;

const children = createRawSnippet(() => ({ render: () => "<p>page content</p>" }));
const READY = "Hold a spool to the back of your phone";
const REST = "Use this price for the rest of this delivery's PLA Basic?";

let native: FakeBridge;
let serverUp = true;
let defaultPrice: number | null = 1999;
/** The household currency provisioning hands the phone; absent from an older server. */
let currency: string | undefined;
/** The scans the server recorded (every scan but a lookup), as sent. */
let sent: { action: string; price_minor?: number }[] = [];

function answer(action: string) {
  return {
    feedback: "ok",
    event_id: null,
    state: action === "lookup" ? "unknown" : "sealed",
    product: {
      id: 1,
      display_name: "Black PLA Basic",
      filament_type: "PLA",
      color_rgba: "000000FF",
      material_id: "GFA00",
      variant_id: "A00-K00",
      default_price_minor: defaultPrice,
    },
    spool:
      action === "lookup"
        ? null
        : {
            id: 7,
            state: "sealed",
            received_at: "2026-11-30T10:00:00Z",
            opened_at: null,
            emptied_at: null,
            remaining_pct: null,
          },
    actions: action === "lookup" ? ["received", "opened", "empty"] : [],
    suggested: action === "lookup" ? "received" : null,
    placeholder: false,
  };
}

async function openScan(): Promise<void> {
  await savePairing(PAIRING, "AABB");
  render(Layout, { children });
  await screen.findByText("page content");
  render(ScanPage);
  await screen.findByText(READY);
}

async function deliveryOn(): Promise<void> {
  await userEvent.click(screen.getByRole("button", { name: "Delivery" }));
  expect(screen.getByText("Ready")).toBeInTheDocument();
}

/** The nth spool with this tag's blocks: each its own tag, so none is a repeat. */
function spool(n: number, blocks: string[] = tags[0].blocks) {
  return { ...tagRead(blocks), tagUid: `0102030${n}` };
}

/** Tap a spool and choose New in the Delivery panel. */
async function chooseNew(n: number, blocks?: string[]): Promise<void> {
  native.tap(spool(n, blocks));
  const panel = await screen.findByRole("region", { name: "Scanned spool" });
  await userEvent.click(within(panel).getByRole("button", { name: "New" }));
}

async function enterPrice(text: string): Promise<void> {
  const field = await screen.findByRole("textbox", { name: /^Price/ });
  await userEvent.clear(field);
  await userEvent.type(field, text);
  await userEvent.click(screen.getByRole("button", { name: "Save price" }));
}

async function next(): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name: "Scan next" }));
  await screen.findByText("Ready");
}

function deliveryRows(): HTMLElement[] {
  const list = screen.getByRole("list", { name: "Spools in this delivery" });
  return within(list).getAllByRole("listitem");
}

beforeEach(() => {
  native = fakeBridge();
  setBridge(native);
  serverUp = true;
  defaultPrice = 1999;
  currency = undefined;
  sent = [];
  vi.stubGlobal(
    "fetch",
    fakeFetch({
      "GET /api/v1/devices/provisioning": () => ({
        status: 200,
        body: { kdf_salt: "AABB", ...(currency ? { currency } : {}) },
      }),
      "POST /api/v1/devices/heartbeat": () => (serverUp ? { status: 204 } : new TypeError("down")),
      "POST /api/v1/scans": (body) => {
        if (!serverUp) return new TypeError("down");
        const scan = body as { action: string; price_minor?: number };
        if (scan.action !== "lookup") sent.push(scan);
        return { status: 200, body: answer(scan.action) };
      },
    }),
  );
});

afterEach(async () => {
  cleanup();
  phone.delivery.clear();
  phone.delivery.on = false;
  setBridge(native);
  await phone.unpair();
  phone.loaded = false;
  setBridge(browserBridge);
  vi.unstubAllGlobals();
});

describe("Delivery asks for a New spool's price", () => {
  it("fills in the default price, and sends the price entered", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);

    expect(await screen.findByRole("textbox", { name: /^Price/ })).toHaveValue("19.99");
    expect(screen.getByText(/· PLA Basic/)).toBeInTheDocument();
    await enterPrice("24.99");
    await userEvent.click(await screen.findByRole("button", { name: "No, ask each time" }));

    await screen.findByText("Recorded New");
    expect(sent).toMatchObject([{ action: "received", price_minor: 2499 }]);
    expect(deliveryRows()[0]).toHaveTextContent("$24.99");
  });

  it("leaves the field empty when the product has no default price", async () => {
    defaultPrice = null;
    await openScan();
    await deliveryOn();
    await chooseNew(0);

    expect(await screen.findByRole("textbox", { name: /^Price/ })).toHaveValue("");
  });

  it("can be skipped, sending no price", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);

    await userEvent.click(await screen.findByRole("button", { name: "Skip" }));

    await screen.findByText("Recorded New");
    expect(sent).toHaveLength(1);
    expect(sent[0]).not.toHaveProperty("price_minor");
    expect(deliveryRows()[0]).not.toHaveTextContent("$");
  });

  it("takes an emptied field as no price", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);

    await userEvent.clear(await screen.findByRole("textbox", { name: /^Price/ }));
    await userEvent.click(screen.getByRole("button", { name: "Save price" }));

    await screen.findByText("Recorded New");
    expect(sent[0]).not.toHaveProperty("price_minor");
  });

  it("refuses an amount it cannot read", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);
    const field = await screen.findByRole("textbox", { name: /^Price/ });

    await userEvent.clear(field);
    await userEvent.type(field, "abc");

    expect(screen.getByText("Enter an amount like 24.99.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save price" })).toBeDisabled();
  });

  it("asks about the rest of the line by name, and after Yes asks no more", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);
    await enterPrice("24.99");

    expect(await screen.findByText(REST)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Yes" }));
    await screen.findByText("Recorded New");
    await next();
    await chooseNew(1);

    await waitFor(() => expect(sent).toHaveLength(2));
    expect(screen.queryByRole("textbox", { name: /^Price/ })).toBeNull();
    expect(sent.map((s) => s.price_minor)).toEqual([2499, 2499]);
  });

  it("asks again for the first spool of another line", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);
    await enterPrice("24.99");
    await userEvent.click(await screen.findByRole("button", { name: "Yes" }));
    await next();

    await chooseNew(1, tags[1].blocks);

    expect(await screen.findByRole("textbox", { name: /^Price/ })).toBeInTheDocument();
    expect(screen.getByText(/· PETG HF/)).toBeInTheDocument();
  });

  it("changes a line's price for later scans only", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);
    await enterPrice("24.99");
    await userEvent.click(await screen.findByRole("button", { name: "Yes" }));
    await next();

    await userEvent.click(screen.getByRole("button", { name: "Change price for PLA Basic" }));
    const field = screen.getByRole("textbox", { name: /New price for PLA Basic/ });
    expect(field).toHaveValue("24.99");
    await userEvent.clear(field);
    await userEvent.type(field, "21.99");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await chooseNew(1);

    await waitFor(() => expect(sent).toHaveLength(2));
    expect(sent.map((s) => s.price_minor)).toEqual([2499, 2199]);
    const rows = deliveryRows();
    expect(rows[0]).toHaveTextContent("$24.99");
    expect(rows[1]).toHaveTextContent("$21.99");
  });

  it("forgets the remembered prices on Clear", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);
    await enterPrice("24.99");
    await userEvent.click(await screen.findByRole("button", { name: "Yes" }));
    await next();

    await userEvent.click(screen.getByRole("button", { name: "Clear" }));

    expect(screen.queryByRole("button", { name: "Change price for PLA Basic" })).toBeNull();
    await chooseNew(1);
    expect(await screen.findByRole("textbox", { name: /^Price/ })).toBeInTheDocument();
  });

  it("records nothing when Back closes the prompt", async () => {
    await openScan();
    await deliveryOn();
    await chooseNew(0);
    await screen.findByRole("textbox", { name: /^Price/ });

    native.pressBack(true);

    expect(await screen.findByText("Ready")).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: /^Price/ })).toBeNull();
    expect(sent).toEqual([]);
  });

  it("queues the price with a scan made offline", async () => {
    serverUp = false;
    await openScan();
    await deliveryOn();
    await chooseNew(0);

    expect(await screen.findByRole("textbox", { name: /^Price/ })).toHaveValue("");
    await enterPrice("24.99");
    await userEvent.click(await screen.findByRole("button", { name: "No, ask each time" }));
    await screen.findByText("Queued New");
    expect(deliveryRows()[0]).toHaveTextContent("$24.99");

    serverUp = true;
    await phone.session!.retry(true);

    expect(sent).toMatchObject([{ action: "received", price_minor: 2499 }]);
  });
});

describe("The household currency on a phone paired with a code", () => {
  it("labels the price and the delivery's rows in the currency the server hands the phone", async () => {
    currency = "EUR";
    await openScan();
    await deliveryOn();
    await chooseNew(0);

    expect(await screen.findByRole("textbox", { name: /^Price \(€\)/ })).toHaveValue("19.99");
    await enterPrice("24.99");
    await userEvent.click(await screen.findByRole("button", { name: "No, ask each time" }));

    await screen.findByText("Recorded New");
    expect(deliveryRows()[0]).toHaveTextContent("€24.99");
  });

  it("keeps the currency it was last handed when it starts offline", async () => {
    serverUp = false;
    await saveCurrency("EUR");
    await openScan();
    await deliveryOn();
    await chooseNew(0);

    expect(await screen.findByRole("textbox", { name: /^Price \(€\)/ })).toBeInTheDocument();
  });
});

describe("Outside Delivery", () => {
  it("records New with no price step", async () => {
    await openScan();
    native.tap(spool(0));

    await userEvent.click(await screen.findByRole("button", { name: "New" }));

    await screen.findByText("Recorded just now · spool #7");
    expect(sent).toHaveLength(1);
    expect(sent[0]).not.toHaveProperty("price_minor");
    expect(screen.queryByRole("textbox", { name: /^Price/ })).toBeNull();
  });
});
