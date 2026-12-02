import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "#lib/api/client.ts";
import type { ReviewOut } from "#lib/api/types.ts";
import type { Role } from "#lib/roles.ts";
import { event, me, product, spoolDetail } from "../test/fixtures.ts";

const admin = vi.hoisted(() => ({
  getReview: vi.fn(),
  acceptEvent: vi.fn(),
  acceptAsNew: vi.fn(),
  unacceptEvent: vi.fn(),
  dismissTag: vi.fn(),
  restoreTag: vi.fn(),
  dismissLikelyEmpty: vi.fn(),
  restoreLikelyEmpty: vi.fn(),
  sameProduct: vi.fn(),
  keepSeparate: vi.fn(),
  restoreDuplicate: vi.fn(),
}));
vi.mock("#lib/api/admin.ts", () => admin);

const stock = vi.hoisted(() => ({
  getSpool: vi.fn(),
  undoEvent: vi.fn(),
  recordAction: vi.fn(),
  waitingIn: (r: ReviewOut) => r.flagged_events.length,
}));
vi.mock("#lib/api/stock.ts", () => stock);

const { session } = await import("#lib/auth/session.svelte.ts");
const ReviewPage = (await import("./review/+page.svelte")).default;

function signedInAs(role: Role): void {
  session.user = me(role);
  session.loaded = true;
}

beforeEach(() => signedInAs("editor"));
afterEach(() => vi.resetAllMocks());

/** The AMS saw spool #11 first; spool #10's flagged Empty came from a scan. */
const FROM_AMS = event({
  id: "f2",
  type: "opened",
  source: "ams",
  flagged: true,
  spool_id: 11,
  device_id: null,
  device_name: null,
  can_accept_as_new: true,
});
const SCANNED = event({ id: "f1", type: "empty", flagged: true, spool_id: 10 });

function review(flagged = [SCANNED, FROM_AMS]): ReviewOut {
  return {
    flagged_events: flagged,
    unidentified_tags: [],
    likely_empty: [],
    possible_duplicates: [],
  };
}

function withDefaultPrice(price: number | null) {
  return spoolDetail({ id: 11, product: product({ default_price_minor: price }) });
}

async function openDialog(): Promise<HTMLElement> {
  await userEvent.click(
    await screen.findByRole("button", { name: "Accept Black PLA Basic #11 as new" }),
  );
  return screen.findByRole("dialog", { name: "Accept as new" });
}

describe("Accept as new in Review", () => {
  it("is offered beside Accept and Undo only on an AMS Opened on a spool it saw first", async () => {
    admin.getReview.mockResolvedValue(review());
    render(ReviewPage);

    await screen.findByRole("button", { name: "Accept Black PLA Basic #11 as new" });
    expect(screen.getAllByRole("button", { name: /as new$/ })).toHaveLength(1);
    expect(screen.getByRole("button", { name: /^Accept Opened/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Undo Opened/ })).toBeInTheDocument();
  });

  it("is not offered to viewers", async () => {
    signedInAs("viewer");
    admin.getReview.mockResolvedValue(review());
    render(ReviewPage);

    await screen.findByRole("heading", { name: "Opened, flagged" });
    expect(screen.queryByRole("button", { name: /as new$/ })).toBeNull();
  });

  it("takes the spool price, filled in with the default price, and can bring it back", async () => {
    admin.getReview
      .mockResolvedValueOnce(review())
      .mockResolvedValueOnce(review([SCANNED]))
      .mockResolvedValue(review());
    stock.getSpool.mockResolvedValue(withDefaultPrice(2499));
    admin.acceptAsNew.mockResolvedValue(event({ id: "r1", type: "received", spool_id: 11 }));
    stock.undoEvent.mockResolvedValue({});
    admin.unacceptEvent.mockResolvedValue({});
    render(ReviewPage);

    const dialog = await openDialog();
    const price = within(dialog).getByRole("textbox", { name: /Spool price/ });
    expect(await within(dialog).findByDisplayValue("24.99")).toBe(price);
    expect(stock.getSpool).toHaveBeenCalledWith(11);
    await userEvent.clear(price);
    await userEvent.type(price, "19.5");
    await userEvent.click(within(dialog).getByRole("button", { name: "Accept as new" }));

    expect(admin.acceptAsNew).toHaveBeenCalledWith("f2", 1950);
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Accepted Black PLA Basic #11 as new.",
    );
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("button", { name: /as new$/ })).toBeNull();

    // Bring back undoes the Received and returns the Opened to Review.
    await userEvent.click(screen.getByRole("button", { name: "Bring back" }));
    expect(stock.undoEvent).toHaveBeenCalledWith("r1");
    expect(admin.unacceptEvent).toHaveBeenCalledWith("f2");
    expect(await screen.findByText("Brought back to Review.")).toBeInTheDocument();
  });

  it("skips the price when the field is left empty", async () => {
    admin.getReview.mockResolvedValue(review());
    stock.getSpool.mockResolvedValue(withDefaultPrice(null));
    admin.acceptAsNew.mockResolvedValue(event({ id: "r1", type: "received", spool_id: 11 }));
    render(ReviewPage);

    const dialog = await openDialog();
    expect(within(dialog).getByRole("textbox", { name: /Spool price/ })).toHaveValue("");
    await userEvent.click(within(dialog).getByRole("button", { name: "Accept as new" }));

    expect(admin.acceptAsNew).toHaveBeenCalledWith("f2", null);
  });

  it("refuses a price it cannot read, and Cancel changes nothing", async () => {
    admin.getReview.mockResolvedValue(review());
    stock.getSpool.mockResolvedValue(withDefaultPrice(null));
    render(ReviewPage);

    const dialog = await openDialog();
    await userEvent.type(within(dialog).getByRole("textbox", { name: /Spool price/ }), "abc");
    expect(within(dialog).getByText("Enter an amount like 24.99.")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Accept as new" })).toBeDisabled();

    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(admin.acceptAsNew).not.toHaveBeenCalled();
  });

  it("starts empty when the default price cannot load, and Escape closes it", async () => {
    admin.getReview.mockResolvedValue(review());
    stock.getSpool.mockRejectedValue(new ApiError(0, "down"));
    render(ReviewPage);

    const dialog = await openDialog();
    const price = within(dialog).getByRole("textbox", { name: /Spool price/ });
    await vi.waitFor(() => expect(stock.getSpool).toHaveBeenCalled());
    expect(price).toHaveValue("");
    expect(within(dialog).getByRole("button", { name: "Accept as new" })).toBeEnabled();

    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(admin.acceptAsNew).not.toHaveBeenCalled();
  });

  it("shows a refusal in the dialog", async () => {
    admin.getReview.mockResolvedValue(review());
    stock.getSpool.mockResolvedValue(withDefaultPrice(null));
    admin.acceptAsNew.mockRejectedValue(
      new ApiError(409, "only an AMS Opened on a spool the AMS saw first can be accepted as new"),
    );
    render(ReviewPage);

    const dialog = await openDialog();
    await userEvent.click(within(dialog).getByRole("button", { name: "Accept as new" }));

    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "only an AMS Opened on a spool the AMS saw first can be accepted as new",
    );
  });
});
