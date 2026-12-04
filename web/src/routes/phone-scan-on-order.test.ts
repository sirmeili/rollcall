// Scan and Delivery say when a spool was on order: the scan's answer says how many of the
// product are still on order when this spool's arrival took one off.
import { cleanup, render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { browserBridge, setBridge } from "#lib/phone/bridge.ts";
import { savePairing } from "#lib/phone/pairing-store.ts";
import { fakeBridge, fakeFetch, PAIRING, tagRead, type FakeBridge } from "../test/fake-bridge.ts";
import tags from "../test/tags.json";

const nav = vi.hoisted(() => ({
  page: { url: new URL("https://localhost/scan") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto, beforeNavigate: vi.fn() }));

const { phone } = await import("#lib/phone/phone-state.svelte.ts");
const ScanPage = (await import("./scan/+page.svelte")).default;

const READY = "Hold a spool to the back of your phone";

let native: FakeBridge;
let serverUp = true;
/** What each Received answers for on order, in turn: still on order, or null for none. */
let stillOnOrder: (number | null)[] = [];

function answer(action: string) {
  const still = action === "lookup" ? null : (stillOnOrder.shift() ?? null);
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
    ...(still === null ? {} : { on_order: { still_on_order: still } }),
  };
}

async function openScan(): Promise<void> {
  await savePairing(PAIRING, "AABB");
  await phone.load();
  render(ScanPage);
  await screen.findByText(READY);
}

/** The nth spool's tag: each its own tag, so no scan is a repeat of the one before. */
function spool(n: number) {
  return { ...tagRead(tags[0].blocks), tagUid: `0102030${n}` };
}

/** Tap a new spool (the nth, so no two are the same spool) and choose New, outside
 * Delivery. */
async function receive(n = 0): Promise<void> {
  native.tap(spool(n));
  await userEvent.click(await screen.findByRole("button", { name: "New" }));
}

/** Tap a new spool and choose New in the Delivery panel, skipping its price. */
async function receiveInDelivery(done: string, n = 0): Promise<void> {
  native.tap(spool(n));
  const panel = await screen.findByRole("region", { name: "Scanned spool" });
  await userEvent.click(within(panel).getByRole("button", { name: "New" }));
  await userEvent.click(await screen.findByRole("button", { name: "Skip" }));
  await screen.findByText(done);
}

function deliveryRows(): HTMLElement[] {
  const list = screen.getByRole("list", { name: "Spools in this delivery" });
  return within(list).getAllByRole("listitem");
}

beforeEach(() => {
  native = fakeBridge();
  setBridge(native);
  serverUp = true;
  stillOnOrder = [];
  vi.stubGlobal(
    "fetch",
    fakeFetch({
      "GET /api/v1/devices/provisioning": () => ({ status: 200, body: { kdf_salt: "AABB" } }),
      "POST /api/v1/devices/heartbeat": () => (serverUp ? { status: 204 } : new TypeError("down")),
      "POST /api/v1/scans": (body) => {
        if (!serverUp) return new TypeError("down");
        return { status: 200, body: answer((body as { action: string }).action) };
      },
      "POST /api/v1/events/": () => ({ status: 200, body: {} }),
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

describe("Scan says when a spool was on order", () => {
  it("shows how many are still on order, then that all arrived", async () => {
    stillOnOrder = [1, 0];
    await openScan();

    await receive();
    expect(await screen.findByText("Was on order · 1 still on order")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Scan next" }));
    await screen.findByText(READY);

    await receive(1);
    expect(await screen.findByText("Was on order · all arrived")).toBeInTheDocument();
  });

  it("says nothing for a spool that was not on order", async () => {
    await openScan();

    await receive();

    expect(await screen.findByText("Recorded just now · spool #7")).toBeInTheDocument();
    expect(screen.queryByText(/Was on order/)).toBeNull();
  });
});

describe("Delivery says when a spool was on order", () => {
  async function deliveryOn(): Promise<void> {
    await userEvent.click(screen.getByRole("button", { name: "Delivery" }));
    expect(screen.getByText("Ready")).toBeInTheDocument();
  }

  it("keeps the line on each row, none on a spool not on order", async () => {
    stillOnOrder = [1, 0, null];
    await openScan();
    await deliveryOn();

    for (let i = 0; i < 3; i++) {
      await receiveInDelivery("Recorded New", i);
      await userEvent.click(screen.getByRole("button", { name: "Scan next" }));
      await screen.findByText("Ready");
    }

    const rows = deliveryRows();
    expect(rows[0]).toHaveTextContent("Was on order · 1 still on order");
    expect(rows[1]).toHaveTextContent("Was on order · all arrived");
    expect(rows[2]).not.toHaveTextContent("Was on order");
  });

  it("drops the line from an undone row", async () => {
    stillOnOrder = [1];
    await openScan();
    await deliveryOn();
    await receiveInDelivery("Recorded New");
    await userEvent.click(screen.getByRole("button", { name: "Scan next" }));
    await screen.findByText("Ready");
    const [row] = deliveryRows();
    expect(row).toHaveTextContent("Was on order · 1 still on order");

    await userEvent.click(within(row).getByRole("button", { name: "Undo" }));

    expect(await within(row).findByText("Undone")).toBeInTheDocument();
    expect(row).not.toHaveTextContent("Was on order");
  });

  it("gives a queued spool's row the line once it is sent, and nothing before", async () => {
    stillOnOrder = [1];
    serverUp = false;
    await openScan();
    await deliveryOn();
    await receiveInDelivery("Queued New");
    const [row] = deliveryRows();
    expect(row).toHaveTextContent("queued");
    expect(row).not.toHaveTextContent("Was on order");

    serverUp = true;
    await phone.session!.retry(true);

    await waitFor(() => expect(row).toHaveTextContent("Was on order · 1 still on order"));
    expect(row).not.toHaveTextContent("queued");
  });
});
