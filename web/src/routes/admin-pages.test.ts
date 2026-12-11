import { render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "#lib/api/client.ts";
import type {
  DeviceOut,
  EventOut,
  NotificationKind,
  NotificationSetting,
  PrinterOut,
  ReviewOut,
  UserOut,
} from "#lib/api/types.ts";
import type { Role } from "#lib/roles.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { documentReloaded, event, me, product, spoolDetail, spoolRow } from "../test/fixtures.ts";

const nav = vi.hoisted(() => ({ goto: vi.fn() }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const admin = vi.hoisted(() => ({
  getReview: vi.fn(),
  acceptEvent: vi.fn(),
  unacceptEvent: vi.fn(),
  dismissTag: vi.fn(),
  restoreTag: vi.fn(),
  listEvents: vi.fn(),
  listProducts: vi.fn(),
  createProduct: vi.fn(),
  addSpool: vi.fn(),
  listDevices: vi.fn(),
  registerDevice: vi.fn(),
  rotateToken: vi.fn(),
  revokeDevice: vi.fn(),
  deleteDevice: vi.fn(),
  listUsers: vi.fn(),
  createUser: vi.fn(),
  updateUser: vi.fn(),
  changePassword: vi.fn(),
  updateAccount: vi.fn(),
  dismissLikelyEmpty: vi.fn(),
  restoreLikelyEmpty: vi.fn(),
  sameProduct: vi.fn(),
  keepSeparate: vi.fn(),
  restoreDuplicate: vi.fn(),
  listPrinters: vi.fn(),
  unpinPrinter: vi.fn(),
  addPrinter: vi.fn(),
  editPrinter: vi.fn(),
  removePrinter: vi.fn(),
  testPrinter: vi.fn(),
}));
vi.mock("#lib/api/admin.ts", () => admin);

const stock = vi.hoisted(() => ({
  undoEvent: vi.fn(),
  recordAction: vi.fn(),
  reviewCount: vi.fn(),
  waitingIn: (r: ReviewOut) =>
    r.flagged_events.length +
    r.unidentified_tags.length +
    r.likely_empty.length +
    r.possible_duplicates.length,
}));
vi.mock("#lib/api/stock.ts", () => stock);

const { session } = await import("#lib/auth/session.svelte.ts");
const { reviewBadge } = await import("#lib/review-badge.svelte.ts");
const ReviewPage = (await import("./review/+page.svelte")).default;
const ActivityPage = (await import("./activity/+page.svelte")).default;
const NewSpoolPage = (await import("./spools/new/+page.svelte")).default;
const DevicesPage = (await import("./devices/+page.svelte")).default;
const UsersPage = (await import("./users/+page.svelte")).default;
const AccountPage = (await import("./account/+page.svelte")).default;
const PhoneNav = (await import("#lib/components/shell/PhoneNav.svelte")).default;

function signedInAs(role: Role): void {
  session.user = me(role);
  session.loaded = true;
}

beforeEach(() => signedInAs("admin"));
afterEach(() => vi.resetAllMocks());

const UNREADABLE = {
  uid: "A1B2",
  first_seen_at: "2026-11-03T20:44:00Z",
  readable: false,
  decoded: null,
};

function review(overrides: Partial<ReviewOut> = {}): ReviewOut {
  return {
    flagged_events: [event({ id: "f1", type: "empty", flagged: true, spool_id: 10 })],
    unidentified_tags: [UNREADABLE],
    likely_empty: [],
    possible_duplicates: [],
    ...overrides,
  };
}

const DUPLICATE = {
  id: 3,
  product: product({ id: 5, display_name: "PLA Basic #050505", color_rgba: "050505FF" }),
  candidates: [
    product({ id: 7, display_name: "Black PLA Basic", provisional: true, from_catalog: true }),
    product({ id: 8, display_name: "Charcoal PLA Basic", provisional: true, from_catalog: true }),
  ],
  created_at: "2026-11-22T12:00:00Z",
};

describe("Review page", () => {
  it("lists each section and sets the header count", async () => {
    admin.getReview.mockResolvedValue(review());
    render(ReviewPage);

    expect(await screen.findByRole("heading", { name: "Empty, flagged" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Unreadable tag" })).toBeInTheDocument();
    expect(screen.getByText(/No suggestions\./)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Open spool" })).toHaveAttribute("href", "/spools/10");
    expect(reviewBadge.count).toBe(2);
  });

  it("accepts a flagged event, then brings it back", async () => {
    admin.getReview
      .mockResolvedValueOnce(review())
      .mockResolvedValueOnce(review({ flagged_events: [] }))
      .mockResolvedValue(review());
    admin.acceptEvent.mockResolvedValue({});
    admin.unacceptEvent.mockResolvedValue({});
    render(ReviewPage);

    await userEvent.click(await screen.findByRole("button", { name: /^Accept Empty/ }));
    expect(admin.acceptEvent).toHaveBeenCalledWith("f1");
    expect(await screen.findByText("Nothing flagged.")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent(
      "Accepted “Empty” on Black PLA Basic #10.",
    );

    await userEvent.click(screen.getByRole("button", { name: "Bring back" }));
    expect(admin.unacceptEvent).toHaveBeenCalledWith("f1");
    expect(await screen.findByText("Brought back to Review.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Bring back" })).toBeNull();
  });

  it("dismisses a tag and can bring it back", async () => {
    admin.getReview.mockResolvedValue(review());
    admin.dismissTag.mockResolvedValue(undefined);
    admin.restoreTag.mockResolvedValue(undefined);
    render(ReviewPage);

    await userEvent.click(await screen.findByRole("button", { name: /^Dismiss the tag/ }));
    expect(admin.dismissTag).toHaveBeenCalledWith("A1B2");
    expect(await screen.findByText("Dismissed the unreadable tag.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Bring back" }));
    expect(admin.restoreTag).toHaveBeenCalledWith("A1B2");
  });

  it("undoes a flagged event with no way to bring it back", async () => {
    admin.getReview.mockResolvedValue(review());
    stock.undoEvent.mockResolvedValue({});
    render(ReviewPage);

    await userEvent.click(await screen.findByRole("button", { name: /^Undo Empty/ }));

    expect(stock.undoEvent).toHaveBeenCalledWith("f1");
    expect(await screen.findByText("Undid “Empty” on Black PLA Basic #10.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Bring back" })).toBeNull();
  });

  it("marks a likely-empty spool empty", async () => {
    admin.getReview.mockResolvedValue(
      review({ likely_empty: [spoolRow({ id: 16, remaining_pct: 0 })] }),
    );
    stock.recordAction.mockResolvedValue({});
    render(ReviewPage);

    expect(await screen.findByRole("heading", { name: "AMS reports 0% left" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Mark empty" }));
    expect(stock.recordAction).toHaveBeenCalledWith(16, "empty");
  });

  it("shows a refused change and a load failure", async () => {
    admin.getReview.mockResolvedValueOnce(review());
    admin.acceptEvent.mockRejectedValue(new ApiError(409, "the event has been undone"));
    render(ReviewPage);

    await userEvent.click(await screen.findByRole("button", { name: /^Accept/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("the event has been undone.");
  });

  it("says when it cannot load", async () => {
    admin.getReview.mockRejectedValue(new ApiError(0, "down"));
    render(ReviewPage);

    expect(await screen.findByRole("alert")).toHaveTextContent("Cannot reach the server.");
  });

  it("updates items in place when a reload changes them", async () => {
    const opened = event({ id: "f1", type: "opened", flagged: true, spool_id: 10 });
    admin.getReview
      .mockResolvedValueOnce(review({ likely_empty: [spoolRow({ id: 16, remaining_pct: 0 })] }))
      .mockResolvedValue(
        review({
          flagged_events: [opened],
          unidentified_tags: [{ ...UNREADABLE, readable: true, decoded: { filament_type: "PLA" } }],
          likely_empty: [spoolRow({ id: 16, remaining_pct: 2 })],
        }),
      );
    admin.dismissTag.mockResolvedValue(undefined);
    render(ReviewPage);

    await userEvent.click(await screen.findByRole("button", { name: /^Dismiss the tag/ }));

    expect(await screen.findByText("Unknown tag (PLA)")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Opened, flagged" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "AMS reports 2% left" })).toBeInTheDocument();
  });

  it("dismisses a likely-empty suggestion and can bring it back", async () => {
    admin.getReview.mockResolvedValue(
      review({ likely_empty: [spoolRow({ id: 16, remaining_pct: 0 })] }),
    );
    admin.dismissLikelyEmpty.mockResolvedValue(undefined);
    admin.restoreLikelyEmpty.mockResolvedValue(undefined);
    render(ReviewPage);

    await userEvent.click(
      await screen.findByRole("button", { name: "Dismiss the suggestion for Black PLA Basic #16" }),
    );
    expect(admin.dismissLikelyEmpty).toHaveBeenCalledWith(16);
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Dismissed the suggestion for Black PLA Basic #16.",
    );
    await userEvent.click(screen.getByRole("button", { name: "Bring back" }));
    expect(admin.restoreLikelyEmpty).toHaveBeenCalledWith(16);
  });

  it("lists a possible duplicate's candidates and counts it", async () => {
    admin.getReview.mockResolvedValue(review({ possible_duplicates: [DUPLICATE] }));
    render(ReviewPage);

    const item = (await screen.findByRole("heading", { name: "PLA Basic #050505" })).closest(
      "article",
    ) as HTMLElement;
    expect(within(item).getByText(/Black PLA Basic/)).toBeInTheDocument();
    expect(within(item).getByText(/Charcoal PLA Basic/)).toBeInTheDocument();
    expect(reviewBadge.count).toBe(3);
  });

  it("makes a possible duplicate one product, with no way to bring it back", async () => {
    admin.getReview
      .mockResolvedValueOnce(review({ possible_duplicates: [DUPLICATE] }))
      .mockResolvedValue(review());
    admin.sameProduct.mockResolvedValue(undefined);
    render(ReviewPage);

    await userEvent.click(
      await screen.findByRole("button", { name: "Same product as Charcoal PLA Basic" }),
    );

    expect(admin.sameProduct).toHaveBeenCalledWith(3, 8);
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Made PLA Basic #050505 and Charcoal PLA Basic one product.",
    );
    expect(screen.queryByRole("button", { name: "Bring back" })).toBeNull();
    expect(screen.getByText("No possible duplicates.")).toBeInTheDocument();
  });

  it("keeps a possible duplicate separate and can bring it back", async () => {
    admin.getReview.mockResolvedValue(review({ possible_duplicates: [DUPLICATE] }));
    admin.keepSeparate.mockResolvedValue(undefined);
    admin.restoreDuplicate.mockResolvedValue(undefined);
    render(ReviewPage);

    await userEvent.click(
      await screen.findByRole("button", { name: "Keep PLA Basic #050505 separate" }),
    );
    expect(admin.keepSeparate).toHaveBeenCalledWith(3);
    expect(await screen.findByRole("status")).toHaveTextContent("Kept PLA Basic #050505 separate.");

    await userEvent.click(screen.getByRole("button", { name: "Bring back" }));
    expect(admin.restoreDuplicate).toHaveBeenCalledWith(3);
  });

  it("lets viewers look but not resolve", async () => {
    signedInAs("viewer");
    admin.getReview.mockResolvedValue(
      review({
        likely_empty: [spoolRow({ id: 16, remaining_pct: null })],
        possible_duplicates: [DUPLICATE],
      }),
    );
    render(ReviewPage);

    await screen.findByRole("heading", { name: "Empty, flagged" });
    expect(screen.getByRole("heading", { name: "PLA Basic #050505" })).toBeInTheDocument();
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.getByRole("heading", { name: "AMS reports 0% left" })).toBeInTheDocument();
  });
});

describe("Activity page", () => {
  const page = (items = [event({ recorded_at: new Date().toISOString() })], total = 1) => ({
    items,
    total,
    limit: 50,
    offset: 0,
  });

  it("groups events by day and filters by source", async () => {
    admin.listEvents.mockResolvedValue(page());
    render(ActivityPage);

    expect(await screen.findByRole("region", { name: "Today" })).toBeInTheDocument();
    expect(admin.listEvents).toHaveBeenLastCalledWith({ source: undefined, limit: 50, offset: 0 });
    await userEvent.click(screen.getByRole("button", { name: "Web app" }));
    await waitFor(() =>
      expect(admin.listEvents).toHaveBeenLastCalledWith({ source: "ui", limit: 50, offset: 0 }),
    );
  });

  it("loads older events", async () => {
    admin.listEvents
      .mockResolvedValueOnce(page([event({ id: "a" })], 2))
      .mockResolvedValueOnce(page([event({ id: "a" }), event({ id: "b" })], 2));
    render(ActivityPage);

    await userEvent.click(await screen.findByRole("button", { name: "Load older" }));

    expect(admin.listEvents).toHaveBeenLastCalledWith({ source: undefined, limit: 50, offset: 1 });
    await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(2));
    expect(screen.queryByRole("button", { name: "Load older" })).toBeNull();
  });

  it("reports a failure to load older events", async () => {
    admin.listEvents
      .mockResolvedValueOnce(page([event()], 2))
      .mockRejectedValueOnce(new ApiError(0, "down"));
    render(ActivityPage);

    await userEvent.click(await screen.findByRole("button", { name: "Load older" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Cannot reach the server.");
  });

  it("undoes an event and shows undone ones", async () => {
    admin.listEvents.mockResolvedValue(
      page([event({ id: "x", reverted_by: "y", can_undo: false, flagged: true }), event()], 2),
    );
    stock.undoEvent.mockResolvedValueOnce({}).mockRejectedValueOnce(new ApiError(409, "nope"));
    render(ActivityPage);

    expect(await screen.findByText("Undone")).toBeInTheDocument();
    expect(screen.queryByText("Flagged")).toBeNull();
    const undo = screen.getByRole("button", { name: /^Undo Received/ });
    await userEvent.click(undo);
    expect(stock.undoEvent).toHaveBeenCalledWith("e1");
    expect(await screen.findByRole("status")).toHaveTextContent("Undid “Received”");
    expect(admin.listEvents).toHaveBeenLastCalledWith({ source: undefined, limit: 3, offset: 0 });

    await userEvent.click(screen.getByRole("button", { name: /^Undo Received/ }));
    expect(await screen.findByText("nope.")).toBeInTheDocument();
  });

  it("hides undo from viewers and handles empty and failed loads", async () => {
    signedInAs("viewer");
    admin.listEvents.mockResolvedValueOnce(page());
    const { unmount } = render(ActivityPage);
    await screen.findByRole("region", { name: "Today" });
    expect(screen.queryByRole("button", { name: /^Undo/ })).toBeNull();
    unmount();

    admin.listEvents.mockResolvedValueOnce(page([], 0));
    const second = render(ActivityPage);
    expect(await screen.findByText("No events yet.")).toBeInTheDocument();
    second.unmount();

    admin.listEvents.mockRejectedValueOnce(new ApiError(500, "boom"));
    render(ActivityPage);
    expect(await screen.findByRole("alert")).toHaveTextContent("boom.");
  });
});

describe("Activity page after Back or Forward", () => {
  const page = (items: EventOut[], total = items.length) => ({
    items,
    total,
    limit: 50,
    offset: 0,
  });
  const FROM_SCANNER = event({ id: "s", product_name: "Jade White PLA", source: "scanner" });
  const FROM_WEB = event({ id: "w", product_name: "Red PETG", source: "ui" });

  function chip(name: string): HTMLElement {
    return within(screen.getByRole("group", { name: "Filter by source" })).getByRole("button", {
      name,
    });
  }

  it("captures the source chosen on the page", async () => {
    admin.listEvents.mockResolvedValue(page([FROM_WEB]));
    const { component } = render(ActivityPage);
    await screen.findByText("Red PETG");

    expect(component.snapshot.capture()).toBe("all");
    await userEvent.click(chip("Scanners"));

    expect(component.snapshot.capture()).toBe("scanner");
  });

  it("restores the source and loads the first events for it", async () => {
    admin.listEvents.mockImplementation(({ source }: { source?: string }) =>
      Promise.resolve(page(source === "scanner" ? [FROM_SCANNER] : [FROM_WEB], 80)),
    );
    const { component } = render(ActivityPage);

    component.snapshot.restore("scanner");

    expect(await screen.findByText("Jade White PLA")).toBeInTheDocument();
    expect(screen.queryByText("Red PETG")).toBeNull();
    expect(chip("Scanners")).toHaveAttribute("aria-pressed", "true");
    expect(chip("All")).toHaveAttribute("aria-pressed", "false");
    expect(admin.listEvents).toHaveBeenLastCalledWith({
      source: "scanner",
      limit: 50,
      offset: 0,
    });
  });

  it("keeps the restored source's events when the answer for all sources comes later", async () => {
    let answerAll: (value: ReturnType<typeof page>) => void = () => {};
    admin.listEvents
      .mockImplementationOnce(() => new Promise((resolve) => (answerAll = resolve)))
      .mockResolvedValueOnce(page([FROM_SCANNER]));
    const { component } = render(ActivityPage);

    component.snapshot.restore("scanner");
    expect(await screen.findByText("Jade White PLA")).toBeInTheDocument();
    answerAll(page([FROM_WEB]));
    // Let the late answer settle before checking it changed nothing.
    await new Promise((settled) => setTimeout(settled, 0));

    expect(screen.getByText("Jade White PLA")).toBeInTheDocument();
    expect(screen.queryByText("Red PETG")).toBeNull();
  });

  it("keeps the restored source's events when loading all sources fails later", async () => {
    let failAll: (error: Error) => void = () => {};
    admin.listEvents
      .mockImplementationOnce(() => new Promise((_, reject) => (failAll = reject)))
      .mockResolvedValueOnce(page([FROM_SCANNER]));
    const { component } = render(ActivityPage);

    component.snapshot.restore("scanner");
    expect(await screen.findByText("Jade White PLA")).toBeInTheDocument();
    failAll(new ApiError(500, "boom"));
    // Let the late failure settle before checking it changed nothing.
    await new Promise((settled) => setTimeout(settled, 0));

    expect(screen.getByText("Jade White PLA")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("starts a reload at all sources", async () => {
    documentReloaded();
    admin.listEvents.mockResolvedValue(page([FROM_WEB]));
    const { component } = render(ActivityPage);

    component.snapshot.restore("scanner");

    expect(await screen.findByText("Red PETG")).toBeInTheDocument();
    expect(chip("All")).toHaveAttribute("aria-pressed", "true");
    expect(admin.listEvents).toHaveBeenCalledExactlyOnceWith({
      source: undefined,
      limit: 50,
      offset: 0,
    });
  });

  it("starts at all sources on a fresh visit", async () => {
    admin.listEvents.mockResolvedValue(page([FROM_WEB]));
    render(ActivityPage);

    expect(await screen.findByText("Red PETG")).toBeInTheDocument();
    expect(chip("All")).toHaveAttribute("aria-pressed", "true");
    expect(admin.listEvents).toHaveBeenCalledExactlyOnceWith({
      source: undefined,
      limit: 50,
      offset: 0,
    });
  });
});

describe("Add a spool by hand", () => {
  beforeEach(() => signedInAs("editor"));

  it("adds a spool for an existing product and opens it in the form's place in history", async () => {
    admin.listProducts.mockResolvedValue([product({ id: 4 })]);
    admin.addSpool.mockResolvedValue(spoolDetail({ id: 21 }));
    render(NewSpoolPage);

    await userEvent.click(await screen.findByRole("button", { name: "Add spool" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Choose a product.");

    await userEvent.selectOptions(screen.getByLabelText("Product", { selector: "select" }), "4");
    await userEvent.type(screen.getByLabelText(/Location/), "Bin 3");
    await userEvent.click(screen.getByRole("button", { name: "Add spool" }));

    expect(admin.addSpool).toHaveBeenCalledWith({ product_id: 4, location: "Bin 3", notes: null });
    expect(nav.goto).toHaveBeenCalledWith("/spools/21", { replaceState: true });
    expect(admin.createProduct).not.toHaveBeenCalled();
  });

  it("creates a provisional product first, once", async () => {
    admin.listProducts.mockResolvedValue([]);
    admin.createProduct.mockResolvedValue(product({ id: 9, provisional: true }));
    admin.addSpool
      .mockRejectedValueOnce(new ApiError(0, "down"))
      .mockResolvedValueOnce(spoolDetail({ id: 22 }));
    render(NewSpoolPage);

    // With no products yet, the form starts on "A new product".
    await userEvent.type(await screen.findByLabelText("Name"), "TPU 95A HF Black");
    await userEvent.type(screen.getByLabelText("Filament type"), "TPU");
    await userEvent.click(screen.getByRole("button", { name: "Add spool" }));

    expect(admin.createProduct).toHaveBeenCalledWith({
      display_name: "TPU 95A HF Black",
      filament_type: "TPU",
      color_rgba: "808080FF",
    });
    expect(await screen.findByRole("alert")).toHaveTextContent("Cannot reach the server.");
    expect(screen.getByRole("button", { name: "Add spool" })).toBeVisible();
    expect(nav.goto).not.toHaveBeenCalled();

    await userEvent.click(screen.getByRole("button", { name: "Add spool" }));
    await waitFor(() =>
      expect(nav.goto).toHaveBeenCalledWith("/spools/22", { replaceState: true }),
    );
    expect(admin.createProduct).toHaveBeenCalledTimes(1);
    expect(admin.addSpool).toHaveBeenLastCalledWith({ product_id: 9, location: null, notes: null });
  });

  it("checks the new product's fields", async () => {
    admin.listProducts.mockResolvedValue([product()]);
    render(NewSpoolPage);

    await userEvent.click(await screen.findByLabelText("A new product"));
    await userEvent.click(screen.getByRole("button", { name: "Add spool" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("Enter the product's name.");
    expect(admin.createProduct).not.toHaveBeenCalled();
  });

  it("is refused to viewers, and reports a load failure", async () => {
    signedInAs("viewer");
    const { unmount } = render(NewSpoolPage);
    expect(screen.getByRole("heading", { name: "No access" })).toBeInTheDocument();
    expect(admin.listProducts).not.toHaveBeenCalled();
    unmount();

    signedInAs("editor");
    admin.listProducts.mockRejectedValue(new ApiError(0, "down"));
    render(NewSpoolPage);
    expect(await screen.findByRole("alert")).toHaveTextContent("Cannot reach the server.");
  });
});

function scanner(overrides: Partial<DeviceOut> = {}): DeviceOut {
  return {
    id: "workbench",
    name: "Workbench scanner",
    created_at: "2026-11-01T00:00:00Z",
    last_seen_at: new Date().toISOString(),
    fw_version: "0.3.1",
    queue_length: 0,
    online: true,
    revoked: false,
    deletable: false,
    ...overrides,
  };
}

describe("Devices page", () => {
  beforeEach(() => admin.listPrinters.mockResolvedValue([]));

  /** The names on the Scanners section's cards, in page order. */
  function scannerNames(): (string | null)[] {
    return within(screen.getByRole("region", { name: "Scanners" }))
      .getAllByRole("article")
      .map((card) => card.getAttribute("aria-label"));
  }

  it("lists scanners with their status", async () => {
    admin.listDevices.mockResolvedValue([
      scanner(),
      scanner({
        id: "garage",
        name: "Garage",
        online: false,
        last_seen_at: null,
        fw_version: null,
      }),
      scanner({ id: "old", name: "Old", revoked: true }),
    ]);
    render(DevicesPage);

    const workbench = await screen.findByRole("article", { name: "Workbench scanner" });
    expect(within(workbench).getByText("Online")).toBeInTheDocument();
    expect(within(workbench).getByText("0.3.1")).toBeInTheDocument();
    const garage = screen.getByRole("article", { name: "Garage" });
    expect(within(garage).getByText("Offline")).toBeInTheDocument();
    expect(within(garage).getByText(/Never seen/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("switch", { name: "Show revoked (1)" }));
    const old = screen.getByRole("article", { name: "Old" });
    expect(within(old).queryByRole("button", { name: "Revoke" })).toBeNull();
    expect(within(old).getByRole("button", { name: "New token (re-enable)" })).toBeInTheDocument();
    expect(await screen.findByText(/No printers yet/)).toBeInTheDocument();
  });

  it("registers a scanner and shows its token once", async () => {
    admin.listDevices.mockResolvedValue([]);
    admin.registerDevice.mockResolvedValue({
      ...scanner({ id: "office-scanner", name: "Office scanner" }),
      token: "rcd_secret",
    });
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    render(DevicesPage);

    expect(await screen.findByText(/No scanners yet/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Register scanner" }));
    await userEvent.click(screen.getByRole("button", { name: "Create token" }));
    expect(screen.getByRole("alert")).toHaveTextContent("Enter a name.");

    await userEvent.type(screen.getByLabelText("Name"), "Office scanner");
    expect(screen.getByLabelText("ID")).toHaveValue("office-scanner");
    await userEvent.click(screen.getByRole("button", { name: "Create token" }));

    expect(admin.registerDevice).toHaveBeenCalledWith("office-scanner", "Office scanner");
    const panel = await screen.findByRole("alert", { name: "New token for Office scanner" });
    expect(panel).toHaveTextContent("rcd_secret");
    await userEvent.click(within(panel).getByRole("button", { name: "Copy" }));
    expect(writeText).toHaveBeenCalledWith("rcd_secret");
    expect(await within(panel).findByText("Copied.")).toBeInTheDocument();

    const address = within(panel).getByLabelText("Server address for the phone");
    expect(address).toHaveValue(window.location.origin);
    await userEvent.clear(address);
    await userEvent.type(address, "http://localhost:8000");
    await userEvent.click(within(panel).getByRole("button", { name: "Show QR code" }));
    expect(within(panel).getByRole("status")).toHaveTextContent(/can't reach localhost/);
    await userEvent.clear(address);
    await userEvent.type(address, "filament.local");
    await userEvent.click(within(panel).getByRole("button", { name: "Show QR code" }));
    expect(within(panel).getByRole("status")).toHaveTextContent(/full address/);
    expect(address).toHaveAttribute("aria-invalid", "true");
    expect(within(panel).queryByRole("img")).toBeNull();

    await userEvent.clear(address);
    await userEvent.type(address, "https://filament.example.com");
    await userEvent.click(within(panel).getByRole("button", { name: "Show QR code" }));
    const qr = within(panel).getByRole("img", { name: "Pairing QR code for Office scanner" });
    expect(qr.querySelector("path")?.getAttribute("d")).toMatch(/^M/);
    expect(within(panel).queryByLabelText("Server address for the phone")).toBeNull();

    await userEvent.click(within(panel).getByRole("button", { name: "Done" }));
    expect(screen.queryByText("rcd_secret")).toBeNull();
  });

  it("checks the ID and reports a taken one", async () => {
    admin.listDevices.mockResolvedValue([]);
    admin.registerDevice.mockRejectedValue(
      new ApiError(409, "a device with this id already exists"),
    );
    Object.defineProperty(navigator, "clipboard", { value: undefined, configurable: true });
    render(DevicesPage);

    await userEvent.click(await screen.findByRole("button", { name: "Register scanner" }));
    await userEvent.type(screen.getByLabelText("Name"), "Shelf");
    await userEvent.clear(screen.getByLabelText("ID"));
    await userEvent.type(screen.getByLabelText("ID"), "-bad");
    await userEvent.click(screen.getByRole("button", { name: "Create token" }));
    expect(screen.getByRole("alert")).toHaveTextContent("IDs use lower-case letters");

    await userEvent.clear(screen.getByLabelText("ID"));
    await userEvent.type(screen.getByLabelText("ID"), "shelf");
    await userEvent.type(screen.getByLabelText("Name"), " 2");
    expect(screen.getByLabelText("ID")).toHaveValue("shelf");
    await userEvent.click(screen.getByRole("button", { name: "Create token" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("already exists.");

    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByLabelText("Name")).toBeNull();
  });

  it("rotates a token and revokes a scanner after confirming", async () => {
    admin.listDevices.mockResolvedValue([scanner()]);
    admin.rotateToken.mockResolvedValue({ ...scanner(), token: "rcd_new" });
    admin.revokeDevice.mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: vi.fn().mockRejectedValue(new Error("denied")) },
      configurable: true,
    });
    render(DevicesPage);
    const card = await screen.findByRole("article", { name: "Workbench scanner" });

    await userEvent.click(within(card).getByRole("button", { name: "Rotate token" }));
    expect(within(card).getByText("The old token stops working at once.")).toBeInTheDocument();
    await userEvent.click(within(card).getByRole("button", { name: "Cancel" }));
    expect(admin.rotateToken).not.toHaveBeenCalled();

    await userEvent.click(within(card).getByRole("button", { name: "Rotate token" }));
    await userEvent.click(within(card).getByRole("button", { name: "Rotate token" }));
    expect(admin.rotateToken).toHaveBeenCalledWith("workbench");
    const panel = await screen.findByRole("alert", { name: /New token/ });
    await userEvent.click(within(panel).getByRole("button", { name: "Copy" }));
    expect(await within(panel).findByText(/Could not copy/)).toBeInTheDocument();

    const again = screen.getByRole("article", { name: "Workbench scanner" });
    await userEvent.click(within(again).getByRole("button", { name: "Revoke" }));
    await userEvent.click(within(again).getByRole("button", { name: "Revoke" }));
    expect(admin.revokeDevice).toHaveBeenCalledWith("workbench");
    expect(await screen.findByRole("status")).toHaveTextContent("Revoked Workbench scanner.");
  });

  it("says why a revoked device with history is kept", async () => {
    admin.listDevices.mockResolvedValue([
      scanner({ id: "old", name: "Old", revoked: true, deletable: false }),
      scanner({ id: "typo", name: "Typo", revoked: true, deletable: true }),
    ]);
    render(DevicesPage);

    await userEvent.click(await screen.findByRole("switch", { name: "Show revoked (2)" }));
    const old = screen.getByRole("article", { name: "Old" });
    expect(within(old).getByText(/kept because its scans are in spool history/i)).toBeVisible();
    expect(within(old).queryByRole("button", { name: "Delete" })).toBeNull();
    const typo = screen.getByRole("article", { name: "Typo" });
    expect(within(typo).queryByText(/kept because/i)).toBeNull();
  });

  it("deletes a deletable device after confirming", async () => {
    const unused = scanner({ id: "typo", name: "Typo scanner", revoked: true, deletable: true });
    admin.listDevices.mockResolvedValueOnce([scanner(), unused]).mockResolvedValue([scanner()]);
    admin.deleteDevice.mockResolvedValue(undefined);
    render(DevicesPage);
    await userEvent.click(await screen.findByRole("switch", { name: "Show revoked (1)" }));
    const card = screen.getByRole("article", { name: "Typo scanner" });
    const active = screen.getByRole("article", { name: "Workbench scanner" });
    expect(within(active).queryByRole("button", { name: "Delete" })).toBeNull();

    await userEvent.click(within(card).getByRole("button", { name: "Delete" }));
    expect(within(card).getByText(/can't be undone/)).toHaveTextContent(/pair again/);
    await userEvent.click(within(card).getByRole("button", { name: "Cancel" }));
    expect(admin.deleteDevice).not.toHaveBeenCalled();

    await userEvent.click(within(card).getByRole("button", { name: "Delete" }));
    await userEvent.click(within(card).getByRole("button", { name: "Delete" }));
    expect(admin.deleteDevice).toHaveBeenCalledWith("typo");
    expect(await screen.findByRole("status")).toHaveTextContent("Deleted Typo scanner.");
    expect(screen.queryByRole("article", { name: "Typo scanner" })).toBeNull();
  });

  it("hides revoked scanners until Show revoked is switched on", async () => {
    admin.listDevices.mockResolvedValue([
      scanner(),
      scanner({ id: "old", name: "Old", revoked: true }),
      scanner({ id: "gone", name: "Gone", revoked: true }),
    ]);
    render(DevicesPage);

    await screen.findByRole("article", { name: "Workbench scanner" });
    expect(screen.queryByRole("article", { name: "Old" })).toBeNull();
    expect(screen.queryByRole("article", { name: "Gone" })).toBeNull();
    const toggle = screen.getByRole("switch", { name: "Show revoked (2)" });
    expect(toggle).not.toBeChecked();

    await userEvent.click(toggle);
    expect(screen.getByRole("article", { name: "Old" })).toBeInTheDocument();
    expect(screen.getByRole("article", { name: "Gone" })).toBeInTheDocument();
  });

  it("lists active scanners first, then revoked ones, each in ID order", async () => {
    admin.listDevices.mockResolvedValue([
      scanner({ id: "b-old", name: "B old", revoked: true }),
      scanner({ id: "zeta", name: "Zeta" }),
      scanner({ id: "alpha", name: "Alpha" }),
      scanner({ id: "a-old", name: "A old", revoked: true }),
    ]);
    render(DevicesPage);

    await screen.findByRole("article", { name: "Alpha" });
    expect(scannerNames()).toEqual(["Alpha", "Zeta"]);
    await userEvent.click(screen.getByRole("switch", { name: "Show revoked (2)" }));
    expect(scannerNames()).toEqual(["Alpha", "Zeta", "A old", "B old"]);
  });

  it("removes a revoked scanner's card and says where it went", async () => {
    admin.listDevices
      .mockResolvedValueOnce([scanner()])
      .mockResolvedValue([scanner({ revoked: true })]);
    admin.revokeDevice.mockResolvedValue(undefined);
    render(DevicesPage);
    const card = await screen.findByRole("article", { name: "Workbench scanner" });

    await userEvent.click(within(card).getByRole("button", { name: "Revoke" }));
    await userEvent.click(within(card).getByRole("button", { name: "Revoke" }));
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Revoked Workbench scanner. It's under Show revoked, where a new token re-enables it.",
    );
    expect(screen.queryByRole("article", { name: "Workbench scanner" })).toBeNull();
    expect(screen.getByText("No active scanners.")).toBeInTheDocument();
    expect(screen.getByRole("switch", { name: "Show revoked (1)" })).toBeInTheDocument();
    expect(screen.queryByText(/No scanners yet/)).toBeNull();
  });

  it("moves a re-enabled scanner into the active group", async () => {
    admin.listDevices
      .mockResolvedValueOnce([
        scanner({ id: "old", name: "Old", revoked: true }),
        scanner({ id: "zeta", name: "Zeta" }),
      ])
      .mockResolvedValue([
        scanner({ id: "old", name: "Old" }),
        scanner({ id: "zeta", name: "Zeta" }),
      ]);
    admin.rotateToken.mockResolvedValue({
      ...scanner({ id: "old", name: "Old" }),
      token: "rcd_new",
    });
    render(DevicesPage);
    await userEvent.click(await screen.findByRole("switch", { name: "Show revoked (1)" }));
    const card = screen.getByRole("article", { name: "Old" });

    await userEvent.click(within(card).getByRole("button", { name: "New token (re-enable)" }));
    await userEvent.click(within(card).getByRole("button", { name: "Rotate token" }));
    await screen.findByRole("alert", { name: /New token for Old/ });
    expect(scannerNames()).toEqual(["Old", "Zeta"]);
    expect(screen.queryByRole("switch")).toBeNull();
  });

  it("turns the switch off when the last revoked scanner is re-enabled", async () => {
    admin.listDevices
      .mockResolvedValueOnce([
        scanner({ id: "old", name: "Old", revoked: true }),
        scanner({ id: "zeta", name: "Zeta" }),
      ])
      .mockResolvedValueOnce([
        scanner({ id: "old", name: "Old" }),
        scanner({ id: "zeta", name: "Zeta" }),
      ])
      .mockResolvedValue([
        scanner({ id: "old", name: "Old" }),
        scanner({ id: "zeta", name: "Zeta", revoked: true }),
      ]);
    admin.rotateToken.mockResolvedValue({
      ...scanner({ id: "old", name: "Old" }),
      token: "rcd_new",
    });
    admin.revokeDevice.mockResolvedValue(undefined);
    render(DevicesPage);
    await userEvent.click(await screen.findByRole("switch", { name: "Show revoked (1)" }));
    const old = screen.getByRole("article", { name: "Old" });
    await userEvent.click(within(old).getByRole("button", { name: "New token (re-enable)" }));
    await userEvent.click(within(old).getByRole("button", { name: "Rotate token" }));
    await screen.findByRole("alert", { name: /New token for Old/ });
    expect(screen.queryByRole("switch")).toBeNull();

    const zeta = screen.getByRole("article", { name: "Zeta" });
    await userEvent.click(within(zeta).getByRole("button", { name: "Revoke" }));
    await userEvent.click(within(zeta).getByRole("button", { name: "Revoke" }));
    await screen.findByRole("status");
    expect(screen.queryByRole("article", { name: "Zeta" })).toBeNull();
    expect(screen.getByRole("switch", { name: "Show revoked (1)" })).not.toBeChecked();
  });

  it("shows no switch when no scanner is revoked", async () => {
    admin.listDevices.mockResolvedValue([scanner()]);
    render(DevicesPage);

    await screen.findByRole("article", { name: "Workbench scanner" });
    expect(screen.queryByRole("switch")).toBeNull();
  });

  it("prompts to register when no scanner was ever registered, with no switch", async () => {
    admin.listDevices.mockResolvedValue([]);
    render(DevicesPage);

    expect(
      await screen.findByText("No scanners yet. Register one to get its token."),
    ).toBeInTheDocument();
    expect(screen.queryByText("No active scanners.")).toBeNull();
    expect(screen.queryByRole("switch")).toBeNull();
  });

  it("reports failed loads and changes", async () => {
    admin.listDevices.mockResolvedValueOnce([scanner()]).mockResolvedValue([scanner()]);
    admin.revokeDevice.mockRejectedValue(new ApiError(0, "down"));
    const { unmount } = render(DevicesPage);
    const card = await screen.findByRole("article", { name: "Workbench scanner" });
    await userEvent.click(within(card).getByRole("button", { name: "Revoke" }));
    await userEvent.click(within(card).getByRole("button", { name: "Revoke" }));
    expect(await screen.findByRole("status")).toHaveTextContent("Cannot reach the server.");
    unmount();

    admin.listDevices.mockRejectedValue(new ApiError(403, "no"));
    render(DevicesPage);
    expect(await screen.findByRole("alert")).toHaveTextContent("Your role cannot do that.");
  });
});

function user(overrides: Partial<UserOut> = {}): UserOut {
  return {
    id: 2,
    username: "jordan",
    role: "editor",
    requester: false,
    email: null,
    disabled: false,
    created_at: "2026-11-01T00:00:00Z",
    last_login_at: "2026-11-05T14:15:00Z",
    ...overrides,
  };
}

describe("Users page", () => {
  const people = [
    user({ id: 1, username: "frank", role: "admin" }),
    user(),
    user({ id: 3, username: "printshare", role: "viewer", disabled: true, last_login_at: null }),
  ];

  it("lists users, marks you, and describes the roles", async () => {
    admin.listUsers.mockResolvedValue(people);
    render(UsersPage);

    const rows = await screen.findAllByRole("row");
    expect(within(rows[1]).getByText("You")).toBeInTheDocument();
    expect(within(rows[1]).getByLabelText("Role for frank")).toBeDisabled();
    expect(
      within(rows[1])
        .getAllByRole("button")
        .map((b) => b.textContent),
    ).toEqual(["Set email"]);
    expect(within(rows[3]).getByText("Disabled")).toBeInTheDocument();
    expect(within(rows[3]).getByText("Never")).toBeInTheDocument();
    const roles = screen.getByRole("list", { name: "What each role can do" });
    expect(within(roles).getAllByRole("listitem")).toHaveLength(4);
    expect(within(roles).getByText(/goes with any role/)).toBeInTheDocument();
  });

  it("shows a Requester badge and turns Requester on and off", async () => {
    admin.listUsers.mockResolvedValue([
      people[0],
      user({ id: 4, username: "sam", role: "viewer", requester: true }),
    ]);
    admin.updateUser.mockResolvedValue(user());
    render(UsersPage);

    const rows = await screen.findAllByRole("row");
    expect(within(rows[2]).getByText("Requester", { selector: ".pill" })).toBeInTheDocument();
    expect(within(rows[1]).queryByText("Requester", { selector: ".pill" })).toBeNull();
    const box = within(rows[2]).getByRole("checkbox", { name: "Requester (sam)" });
    expect(box).toBeChecked();

    await userEvent.click(box);
    expect(admin.updateUser).toHaveBeenCalledWith(4, { requester: false });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "sam can no longer submit print requests.",
    );

    await userEvent.click(within(rows[1]).getByRole("checkbox", { name: "Requester (frank)" }));
    expect(admin.updateUser).toHaveBeenLastCalledWith(1, { requester: true });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "frank can now submit print requests.",
    );
  });

  it("changes a role, disables and enables", async () => {
    admin.listUsers.mockResolvedValue(people);
    admin.updateUser.mockResolvedValue(user());
    render(UsersPage);

    await userEvent.selectOptions(await screen.findByLabelText("Role for jordan"), "viewer");
    expect(admin.updateUser).toHaveBeenCalledWith(2, { role: "viewer" });
    expect(await screen.findByRole("status")).toHaveTextContent("jordan is now Viewer.");

    await userEvent.click(screen.getByRole("button", { name: "Disable" }));
    expect(admin.updateUser).toHaveBeenLastCalledWith(2, { disabled: true });
    await userEvent.click(screen.getByRole("button", { name: "Enable" }));
    expect(admin.updateUser).toHaveBeenLastCalledWith(3, { disabled: false });
  });

  it("resets a password", async () => {
    admin.listUsers.mockResolvedValue(people);
    admin.updateUser.mockResolvedValue(user());
    render(UsersPage);

    const row = (await screen.findAllByRole("row"))[2];
    await userEvent.click(within(row).getByRole("button", { name: "Reset password" }));
    const set = within(row).getByRole("button", { name: "Set" });
    await userEvent.type(within(row).getByLabelText("New password for jordan"), "short");
    expect(set).toBeDisabled();
    await userEvent.type(within(row).getByLabelText("New password for jordan"), " but long now");
    await userEvent.click(set);

    expect(admin.updateUser).toHaveBeenCalledWith(2, { password: "short but long now" });
    expect(await screen.findByRole("status")).toHaveTextContent("Reset the password for jordan.");

    await userEvent.click(within(row).getByRole("button", { name: "Reset password" }));
    await userEvent.click(within(row).getByRole("button", { name: "Cancel" }));
    expect(within(row).queryByLabelText("New password for jordan")).toBeNull();
  });

  it("shows each address and sets one", async () => {
    admin.listUsers.mockResolvedValue([
      people[0],
      user({ email: "jordan@example.com" }),
      user({ id: 4, username: "sam", role: "viewer" }),
    ]);
    admin.updateUser.mockResolvedValue(user());
    render(UsersPage);

    const rows = await screen.findAllByRole("row");
    expect(within(rows[2]).getByText("jordan@example.com")).toBeInTheDocument();
    expect(within(rows[3]).getByText("No email address")).toBeInTheDocument();
    await userEvent.click(within(rows[3]).getByRole("button", { name: "Set email" }));
    await userEvent.type(
      within(rows[3]).getByLabelText("Email address for sam"),
      "sam@example.com",
    );
    await userEvent.click(within(rows[3]).getByRole("button", { name: "Save" }));

    expect(admin.updateUser).toHaveBeenCalledWith(4, { email: "sam@example.com" });
    expect(await screen.findByRole("status")).toHaveTextContent("Saved the email address for sam.");
  });

  it("changes and removes an address", async () => {
    admin.listUsers.mockResolvedValue([people[0], user({ email: "jordan@example.com" })]);
    admin.updateUser.mockResolvedValue(user());
    render(UsersPage);

    const row = (await screen.findAllByRole("row"))[2];
    await userEvent.click(within(row).getByRole("button", { name: "Change email" }));
    const box = within(row).getByLabelText("Email address for jordan");
    expect(box).toHaveValue("jordan@example.com");
    await userEvent.clear(box);
    await userEvent.click(within(row).getByRole("button", { name: "Save" }));

    expect(admin.updateUser).toHaveBeenCalledWith(2, { email: "" });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Removed the email address for jordan.",
    );

    await userEvent.click(within(row).getByRole("button", { name: "Change email" }));
    await userEvent.click(within(row).getByRole("button", { name: "Cancel" }));
    expect(within(row).queryByLabelText("Email address for jordan")).toBeNull();
  });

  it("shows a refused change", async () => {
    admin.listUsers.mockResolvedValue(people);
    admin.updateUser.mockRejectedValue(new ApiError(409, "cannot remove the last active admin"));
    render(UsersPage);

    await userEvent.selectOptions(await screen.findByLabelText("Role for jordan"), "admin");
    expect(await screen.findByRole("status")).toHaveTextContent(
      "cannot remove the last active admin.",
    );
  });

  it("creates a user", async () => {
    admin.listUsers.mockResolvedValue(people);
    admin.createUser
      .mockRejectedValueOnce(new ApiError(409, "username is taken"))
      .mockResolvedValueOnce(user({ id: 4, username: "sam", role: "viewer" }));
    render(UsersPage);

    await userEvent.click(await screen.findByRole("button", { name: "New user" }));
    await userEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(screen.getByRole("alert")).toHaveTextContent("Enter a username.");
    await userEvent.type(screen.getByLabelText("Username"), "Sam ");
    await userEvent.type(screen.getByLabelText("First password"), "too short");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(screen.getByRole("alert")).toHaveTextContent("at least 12 characters");
    expect(screen.getByText("3 more characters")).toBeInTheDocument();

    await userEvent.type(screen.getByLabelText("First password"), " ok now");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("username is taken.");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));

    expect(admin.createUser).toHaveBeenLastCalledWith("sam", "viewer", "too short ok now", false);
    expect(await screen.findByRole("status")).toHaveTextContent("Created sam (Viewer).");
    expect(screen.queryByLabelText("Username")).toBeNull();
  });

  it("creates a Requester", async () => {
    admin.listUsers.mockResolvedValue(people);
    admin.createUser.mockResolvedValue(
      user({ id: 4, username: "nora", role: "viewer", requester: true }),
    );
    render(UsersPage);

    await userEvent.click(await screen.findByRole("button", { name: "New user" }));
    await userEvent.type(screen.getByLabelText("Username"), "nora");
    await userEvent.click(screen.getByRole("checkbox", { name: "Requester" }));
    await userEvent.type(screen.getByLabelText("First password"), "a long enough password");
    await userEvent.click(screen.getByRole("button", { name: "Create" }));

    expect(admin.createUser).toHaveBeenCalledWith("nora", "viewer", "a long enough password", true);
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Created nora (Viewer, Requester).",
    );
  });

  it("cancels creating, and reports a load failure", async () => {
    admin.listUsers.mockResolvedValueOnce(people);
    const { unmount } = render(UsersPage);
    await userEvent.click(await screen.findByRole("button", { name: "New user" }));
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByLabelText("Username")).toBeNull();
    unmount();

    admin.listUsers.mockRejectedValue(new ApiError(0, "down"));
    render(UsersPage);
    expect(await screen.findByRole("alert")).toHaveTextContent("Cannot reach the server.");
  });

  it("leaves New user to the bottom bar on a phone, which opens the form", async () => {
    viewport().phone = true;
    try {
      admin.listUsers.mockResolvedValue(people);
      render(UsersPage);
      render(PhoneNav, { user: me("admin"), pathname: "/users", reviewCount: 0 });
      const bar = screen.getByRole("navigation", { name: "App" });
      await screen.findByLabelText("Role for jordan");

      expect(screen.getAllByRole("button", { name: "New user" })).toEqual([
        within(bar).getByRole("button", { name: "New user" }),
      ]);
      await userEvent.click(within(bar).getByRole("button", { name: "New user" }));
      expect(screen.getByRole("form", { name: "New user" })).toBeInTheDocument();

      await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
      expect(screen.queryByRole("form", { name: "New user" })).toBeNull();
      await userEvent.click(within(bar).getByRole("button", { name: "New user" }));
      expect(screen.getByLabelText("Username")).toBeInTheDocument();
    } finally {
      viewport().phone = false;
    }
  });

  it("starts with the new-user form closed, whatever was left open before", async () => {
    admin.listUsers.mockResolvedValue(people);
    const first = render(UsersPage);
    await userEvent.click(await screen.findByRole("button", { name: "New user" }));
    first.unmount();

    render(UsersPage);
    expect(await screen.findByRole("button", { name: "New user" })).toBeInTheDocument();
    expect(screen.queryByLabelText("Username")).toBeNull();
  });
});

describe("Account page", () => {
  /** Account, with the password form opened from its row. */
  async function openAccount(): Promise<void> {
    render(AccountPage);
    await userEvent.click(screen.getByRole("button", { name: "Change password" }));
  }

  async function fill(current: string, next: string, confirm = next): Promise<void> {
    for (const [label, value] of [
      ["Current password", current],
      ["New password", next],
      ["Confirm new password", confirm],
    ]) {
      const input = screen.getByLabelText(label);
      await userEvent.clear(input);
      if (value) await userEvent.type(input, value);
    }
    await userEvent.click(screen.getByRole("button", { name: "Save new password" }));
  }

  it("shows the user and changes the password", async () => {
    admin.changePassword.mockResolvedValue(undefined);
    await openAccount();

    expect(screen.getByRole("heading", { name: "frank" })).toBeInTheDocument();
    expect(screen.getByText("Admin")).toBeInTheDocument();
    await fill("old password!", "a new password");

    expect(admin.changePassword).toHaveBeenCalledWith("old password!", "a new password");
    expect(await screen.findByRole("status")).toHaveTextContent("Password changed.");
    expect(screen.getByLabelText("New password")).toHaveValue("");
  });

  it.each([
    ["", "a new password", "a new password", "Enter your current password."],
    ["old", "short", "short", "at least 12 characters"],
    ["old", "a new password", "a new passw0rd", "do not match"],
  ])("checks the form (%s, %s, %s)", async (current, next, confirm, message) => {
    await openAccount();

    await fill(current, next, confirm);

    expect(screen.getByRole("alert")).toHaveTextContent(message);
    expect(admin.changePassword).not.toHaveBeenCalled();
  });

  it.each([
    [new ApiError(403, "current password is wrong"), "The current password is wrong."],
    [new ApiError(429, "too many"), "Too many failed attempts."],
    [new ApiError(422, "passwords must be 12 to 256 characters"), "passwords must be"],
  ])("explains a refusal (%s)", async (error, message) => {
    admin.changePassword.mockRejectedValue(error);
    await openAccount();

    await fill("old password", "a new password");

    expect(await screen.findByRole("alert")).toHaveTextContent(message);
  });

  it("shows the email address and saves a new one", async () => {
    session.user = me("viewer", { email: "frank@example.com" });
    admin.updateAccount.mockResolvedValue(me("viewer", { email: "frank@home.example" }));
    render(AccountPage);

    const box = screen.getByLabelText("Email address");
    expect(box).toHaveValue("frank@example.com");
    await userEvent.clear(box);
    await userEvent.type(box, "frank@home.example");
    await userEvent.click(screen.getByRole("button", { name: "Save email address" }));

    expect(admin.updateAccount).toHaveBeenCalledWith({ email: "frank@home.example" });
    expect(await screen.findByRole("status")).toHaveTextContent("Saved your email address.");
    expect(session.user?.email).toBe("frank@home.example");
  });

  it("removes the email address", async () => {
    session.user = me("viewer", { email: "frank@example.com" });
    admin.updateAccount.mockResolvedValue(me("viewer"));
    render(AccountPage);

    await userEvent.clear(screen.getByLabelText("Email address"));
    await userEvent.click(screen.getByRole("button", { name: "Save email address" }));

    expect(admin.updateAccount).toHaveBeenCalledWith({ email: "" });
    expect(await screen.findByRole("status")).toHaveTextContent("Removed your email address.");
  });

  it("explains a refused email address", async () => {
    admin.updateAccount.mockRejectedValue(
      new ApiError(422, "use an email address like name@example.com, at most 254 characters"),
    );
    render(AccountPage);

    await userEvent.type(screen.getByLabelText("Email address"), "nope");
    await userEvent.click(screen.getByRole("button", { name: "Save email address" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("use an email address like");
  });

  /** The user's Email setting for each kind, as the server gives them. */
  function settings(...rows: [NotificationKind, boolean, boolean?][]): NotificationSetting[] {
    return rows.map(([kind, on, isDefault = true]) => ({
      kind,
      channel: "email",
      on,
      default: isDefault,
    }));
  }

  function emailSwitch(kind: string): HTMLElement {
    return screen.getByRole("checkbox", { name: `Email: ${kind}` });
  }

  it("lists the notifications the user's role can see, each with an Email switch", async () => {
    session.user = me("viewer", {
      requester: true,
      email: "sam@example.com",
      notifications: settings(["request_update", true], ["new_photo", false, false]),
    });
    render(AccountPage);

    const list = screen.getByRole("region", { name: "Notifications" });
    expect(within(list).getAllByRole("checkbox")).toHaveLength(2);
    expect(within(list).getByText("Request update")).toBeInTheDocument();
    expect(within(list).getByText("New photo")).toBeInTheDocument();
    expect(emailSwitch("Request update")).toBeChecked();
    expect(emailSwitch("New photo")).not.toBeChecked();
    expect(emailSwitch("New photo")).toBeEnabled();
    expect(screen.queryByRole("checkbox", { name: "Email: New request" })).toBeNull();
  });

  it("shows New request to Editors, off unless they chose it", async () => {
    session.user = me("editor", {
      email: "eddie@example.com",
      notifications: settings(["new_request", false]),
    });
    render(AccountPage);

    expect(emailSwitch("New request")).not.toBeChecked();
    expect(screen.getByText("A print request is submitted.")).toBeInTheDocument();
  });

  it("turns a notification off and on", async () => {
    session.user = me("admin", {
      email: "frank@example.com",
      notifications: settings(["new_request", true]),
    });
    admin.updateAccount.mockResolvedValue(
      me("admin", {
        email: "frank@example.com",
        notifications: settings(["new_request", false, false]),
      }),
    );
    render(AccountPage);

    const box = emailSwitch("New request");
    await userEvent.click(box);

    expect(admin.updateAccount).toHaveBeenCalledWith({
      notifications: [{ kind: "new_request", channel: "email", on: false }],
    });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "You won't be emailed when a print request is submitted.",
    );
    expect(session.user?.notifications[0]?.on).toBe(false);
    expect(box).not.toBeChecked();

    admin.updateAccount.mockResolvedValue(
      me("admin", {
        email: "frank@example.com",
        notifications: settings(["new_request", true, false]),
      }),
    );
    await userEvent.click(box);

    expect(admin.updateAccount).toHaveBeenLastCalledWith({
      notifications: [{ kind: "new_request", channel: "email", on: true }],
    });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "You'll be emailed when a print request is submitted.",
    );
    expect(box).toBeChecked();
  });

  it("explains a switch that couldn't be saved, and puts it back", async () => {
    session.user = me("viewer", {
      requester: true,
      email: "sam@example.com",
      notifications: settings(["request_update", true]),
    });
    admin.updateAccount.mockRejectedValue(new ApiError(0, "network"));
    render(AccountPage);

    const box = emailSwitch("Request update");
    await userEvent.click(box);

    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(box).toBeChecked();
  });

  it("makes the Email switches unavailable without an address, and says why", async () => {
    session.user = me("admin", { email: null, notifications: settings(["new_request", true]) });
    render(AccountPage);

    expect(emailSwitch("New request")).toBeDisabled();
    expect(
      screen.getByText("Add an email address to get notifications by email."),
    ).toBeInTheDocument();
  });

  it("makes the Email switches unavailable when email is off on this server", async () => {
    session.user = me("admin", {
      email: "frank@example.com",
      email_set_up: false,
      notifications: settings(["new_request", true]),
    });
    render(AccountPage);

    expect(emailSwitch("New request")).toBeDisabled();
    expect(screen.getByText("Email is off on this server.")).toBeInTheDocument();
    expect(screen.queryByText("Add an email address to get notifications by email.")).toBeNull();
  });

  /** Each kind's Email and Phone settings, as the server gives them. */
  function bothChannels(...rows: [NotificationKind, boolean, boolean][]): NotificationSetting[] {
    return rows.flatMap(([kind, email, phone]) => [
      { kind, channel: "email" as const, on: email, default: true },
      { kind, channel: "phone" as const, on: phone, default: true },
    ]);
  }

  function phoneSwitch(kind: string): HTMLElement {
    return screen.getByRole("checkbox", { name: `Phone: ${kind}` });
  }

  it("shows a Phone switch beside each Email switch", async () => {
    session.user = me("viewer", {
      email: "vera@example.com",
      phone_registered: true,
      notifications: bothChannels(["low_stock", false, true], ["nearly_out", false, false]),
    });
    render(AccountPage);

    const list = screen.getByRole("region", { name: "Notifications" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(2);
    expect(emailSwitch("Low stock")).not.toBeChecked();
    expect(phoneSwitch("Low stock")).toBeChecked();
    expect(phoneSwitch("Nearly out")).not.toBeChecked();
    expect(phoneSwitch("Low stock")).toBeEnabled();
    expect(screen.queryByText("Phone notifications need the phone app.")).toBeNull();
  });

  it("names Almost gone after Nearly out and says when it is sent", async () => {
    session.user = me("viewer", {
      email: "vera@example.com",
      phone_registered: true,
      notifications: bothChannels(["nearly_out", false, true], ["almost_gone", false, true]),
    });
    render(AccountPage);

    const list = screen.getByRole("region", { name: "Notifications" });
    const [nearlyOut, almostGone] = within(list).getAllByRole("listitem");
    expect(nearlyOut).toHaveTextContent("Nearly out");
    expect(within(almostGone).getByText("Almost gone")).toBeInTheDocument();
    expect(
      within(almostGone).getByText(
        "A spool in an AMS reaches its almost-gone %, and will soon run out.",
      ),
    ).toBeInTheDocument();
    expect(emailSwitch("Almost gone")).not.toBeChecked();
    expect(phoneSwitch("Almost gone")).toBeChecked();
  });

  it("turns a phone notification off, apart from email", async () => {
    session.user = me("viewer", {
      email: "vera@example.com",
      phone_registered: true,
      notifications: bothChannels(["low_stock", true, true]),
    });
    admin.updateAccount.mockResolvedValue(
      me("viewer", {
        email: "vera@example.com",
        phone_registered: true,
        notifications: bothChannels(["low_stock", true, false]),
      }),
    );
    render(AccountPage);

    await userEvent.click(phoneSwitch("Low stock"));

    expect(admin.updateAccount).toHaveBeenCalledWith({
      notifications: [{ kind: "low_stock", channel: "phone", on: false }],
    });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "You won't get a phone notification when a product becomes low stock.",
    );
    expect(phoneSwitch("Low stock")).not.toBeChecked();
    expect(emailSwitch("Low stock")).toBeChecked();

    admin.updateAccount.mockResolvedValue(
      me("viewer", {
        email: "vera@example.com",
        phone_registered: true,
        notifications: bothChannels(["low_stock", true, true]),
      }),
    );
    await userEvent.click(phoneSwitch("Low stock"));

    expect(await screen.findByRole("status")).toHaveTextContent(
      "You'll get a phone notification when a product becomes low stock.",
    );
  });

  it("says phone notifications need the phone app when no phone is registered", async () => {
    session.user = me("viewer", {
      email: null,
      phone_registered: false,
      notifications: bothChannels(["low_stock", false, true]),
    });
    render(AccountPage);

    expect(screen.getByText("Phone notifications need the phone app.")).toBeInTheDocument();
    // Still chosen ahead, for when the phone app is set up.
    expect(phoneSwitch("Low stock")).toBeEnabled();
    expect(emailSwitch("Low stock")).toBeDisabled();
  });

  it("shows the meter's progress", async () => {
    await openAccount();

    await userEvent.type(screen.getByLabelText("New password"), "abcdef");

    expect(screen.getByRole("meter", { name: "Password length" })).toHaveAttribute(
      "aria-valuenow",
      "6",
    );
    expect(screen.getByText("6 more characters")).toBeInTheDocument();
  });
});

function printer(overrides: Partial<PrinterOut> = {}): PrinterOut {
  return {
    id: 1,
    name: "P1S",
    host: "192.168.1.40",
    port: 8883,
    serial: "01P00A1",
    configured: true,
    access_code_set: true,
    access_code_unreadable: false,
    connection: "connected",
    online: true,
    last_report_at: new Date().toISOString(),
    pinned_sha256: "ab".repeat(32),
    presented_sha256: null,
    slots: [
      {
        ams_index: 0,
        tray_index: 0,
        filament_type: "PLA",
        color_rgba: "000000FF",
        remaining_pct: 85,
        spool: { id: 7, state: "open", product: product() },
        updated_at: "2026-11-06T09:00:00Z",
      },
      {
        ams_index: 0,
        tray_index: 1,
        filament_type: null,
        color_rgba: null,
        remaining_pct: null,
        spool: null,
        updated_at: "2026-11-06T09:00:00Z",
      },
      {
        ams_index: 0,
        tray_index: 2,
        filament_type: "PETG",
        color_rgba: "FF6A13FF",
        remaining_pct: null,
        spool: null,
        updated_at: "2026-11-06T09:00:00Z",
      },
      {
        ams_index: 128,
        tray_index: 0,
        filament_type: "PETG",
        color_rgba: "000000FF",
        remaining_pct: 6,
        spool: { id: 9, state: "open", product: product({ display_name: "Black PETG HF" }) },
        updated_at: "2026-11-06T09:00:00Z",
      },
    ],
    ...overrides,
  };
}

describe("Devices page, printers", () => {
  beforeEach(() => admin.listDevices.mockResolvedValue([]));

  it("shows each printer with its AMS slots", async () => {
    admin.listPrinters.mockResolvedValue([printer()]);
    render(DevicesPage);

    const card = await screen.findByRole("article", { name: "P1S" });
    expect(within(card).getByText("Online")).toBeInTheDocument();
    expect(within(card).getByText(/192\.168\.1\.40:8883/)).toBeInTheDocument();
    expect(within(card).getByRole("heading", { name: "AMS 1" })).toBeInTheDocument();
    const first = within(card).getByRole("listitem", { name: "AMS 1, slot 1" });
    expect(within(first).getByRole("link", { name: /Black PLA Basic #7/ })).toHaveAttribute(
      "href",
      "/spools/7",
    );
    expect(within(first).getByText("85%")).toBeInTheDocument();
    expect(within(card).getByRole("listitem", { name: "AMS 1, slot 2" })).toHaveTextContent(
      "Empty",
    );
    expect(within(card).getByRole("listitem", { name: "AMS 1, slot 3" })).toHaveTextContent(
      /PETG.*No Bambu tag/,
    );
    expect(within(card).getByRole("heading", { name: "AMS HT 1" })).toBeInTheDocument();
    expect(within(card).getByRole("listitem", { name: "AMS HT 1" })).toHaveTextContent(
      /Black PETG HF #9.*6%/,
    );
    expect(within(card).getByText("ABAB ABAB ABAB ABAB")).toBeInTheDocument();
  });

  it("warns about a pin mismatch and forgets the pin after confirming", async () => {
    admin.listPrinters
      .mockResolvedValueOnce([
        printer({ connection: "pin_mismatch", online: false, presented_sha256: "cd".repeat(32) }),
      ])
      .mockResolvedValue([printer({ pinned_sha256: null, slots: [], last_report_at: null })]);
    admin.unpinPrinter.mockResolvedValue(printer({ pinned_sha256: null }));
    render(DevicesPage);

    const card = await screen.findByRole("article", { name: "P1S" });
    expect(within(card).getByText("Pin mismatch")).toBeInTheDocument();
    expect(within(card).getByRole("alert")).toHaveTextContent("CDCD CDCD CDCD CDCD");
    await userEvent.click(within(card).getByRole("button", { name: "Forget pin" }));
    await userEvent.click(within(card).getByRole("button", { name: "Cancel" }));
    expect(admin.unpinPrinter).not.toHaveBeenCalled();

    await userEvent.click(within(card).getByRole("button", { name: "Forget pin" }));
    await userEvent.click(within(card).getByRole("button", { name: "Forget pin" }));

    expect(admin.unpinPrinter).toHaveBeenCalledWith(1);
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Forgot the certificate pin for P1S.",
    );
    const after = screen.getByRole("article", { name: "P1S" });
    expect(within(after).getByText(/No certificate pinned yet/)).toBeInTheDocument();
    expect(within(after).getByText("No AMS reported yet.")).toBeInTheDocument();
    expect(within(after).getByText(/No report yet/)).toBeInTheDocument();
    expect(within(after).queryByRole("button", { name: "Forget pin" })).toBeNull();
  });

  it("shows printers without an access code, offline ones, and a load failure", async () => {
    admin.listPrinters.mockResolvedValueOnce([
      printer({
        id: 1,
        name: "Old",
        configured: false,
        connection: "not_configured",
        access_code_set: false,
      }),
      printer({ id: 2, name: "Garage", online: false, presented_sha256: null }),
      printer({
        id: 3,
        name: "Moved",
        configured: false,
        connection: "not_configured",
        access_code_unreadable: true,
      }),
    ]);
    const { unmount } = render(DevicesPage);
    const old = await screen.findByRole("article", { name: "Old" });
    expect(within(old).getByText("Not connecting")).toBeInTheDocument();
    expect(within(old).getByRole("alert")).toHaveTextContent("No access code saved");
    expect(
      within(screen.getByRole("article", { name: "Moved" })).getByRole("alert"),
    ).toHaveTextContent("can't be read with this server's key");
    expect(
      within(screen.getByRole("article", { name: "Garage" })).getByText("Offline"),
    ).toBeInTheDocument();
    unmount();

    admin.listPrinters.mockRejectedValue(new ApiError(0, "down"));
    render(DevicesPage);
    expect(await screen.findByRole("alert")).toHaveTextContent("Cannot reach the server.");
  });
});

describe("Devices page, adding and changing printers", () => {
  beforeEach(() => {
    admin.listDevices.mockResolvedValue([]);
    admin.listPrinters.mockResolvedValue([]);
  });

  async function fill(form: HTMLElement, values: Record<string, string>): Promise<void> {
    for (const [label, value] of Object.entries(values)) {
      const box = within(form).getByLabelText(label);
      await userEvent.clear(box);
      if (value) await userEvent.type(box, value);
    }
  }

  it("adds a printer after checking the form", async () => {
    admin.addPrinter.mockResolvedValue(printer({ name: "Garage" }));
    render(DevicesPage);

    expect(await screen.findByText(/No printers yet. Add one/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Add printer" }));
    const form = screen.getByRole("form", { name: "Add a printer" });
    expect(within(form).getByLabelText("Port")).toHaveValue("8883");
    expect(within(form).queryByRole("button", { name: "Test" })).toBeNull();

    await userEvent.click(within(form).getByRole("button", { name: "Add printer" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("Enter a name.");
    await fill(form, { Name: "Garage", Address: "http://printer" });
    await userEvent.click(within(form).getByRole("button", { name: "Add printer" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("without http://");
    await fill(form, { Address: "192.168.1.41", Port: "99999" });
    await userEvent.click(within(form).getByRole("button", { name: "Add printer" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("port from 1 to 65535");
    await fill(form, { Port: "8883", Serial: "bad serial" });
    await userEvent.click(within(form).getByRole("button", { name: "Add printer" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("The serial uses");
    await fill(form, { Serial: "01P00A2" });
    await userEvent.click(within(form).getByRole("button", { name: "Add printer" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("Enter the access code");
    expect(admin.addPrinter).not.toHaveBeenCalled();

    await fill(form, { "Access code": "code1234" });
    await userEvent.click(within(form).getByRole("button", { name: "Add printer" }));

    expect(admin.addPrinter).toHaveBeenCalledWith({
      name: "Garage",
      host: "192.168.1.41",
      port: 8883,
      serial: "01P00A2",
      access_code: "code1234",
    });
    expect(await screen.findByRole("status")).toHaveTextContent("Added Garage.");
    expect(screen.queryByRole("form", { name: "Add a printer" })).toBeNull();
  });

  it("shows the server's refusal and can be cancelled", async () => {
    admin.addPrinter.mockRejectedValue(new ApiError(409, "another printer has this serial"));
    render(DevicesPage);

    await userEvent.click(await screen.findByRole("button", { name: "Add printer" }));
    const form = screen.getByRole("form", { name: "Add a printer" });
    await fill(form, {
      Name: "Dup",
      Address: "printer.lan",
      Serial: "01P00A1",
      "Access code": "code1234",
    });
    await userEvent.click(within(form).getByRole("button", { name: "Add printer" }));
    expect(await within(form).findByRole("alert")).toHaveTextContent(
      "another printer has this serial.",
    );

    await userEvent.click(within(form).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("form", { name: "Add a printer" })).toBeNull();
  });

  it("edits only what changed, keeping the saved access code", async () => {
    admin.listPrinters.mockResolvedValue([printer()]);
    admin.editPrinter.mockResolvedValue(printer({ host: "proxy.lan" }));
    render(DevicesPage);

    const card = await screen.findByRole("article", { name: "P1S" });
    expect(within(card).getByText("01P00A1")).toBeInTheDocument();
    await userEvent.click(within(card).getByRole("button", { name: "Edit" }));
    const form = within(card).getByRole("form", { name: "Edit P1S" });
    expect(within(form).getByLabelText("Access code")).toHaveAttribute(
      "placeholder",
      "Saved. Leave empty to keep it.",
    );
    await fill(form, { Address: "proxy.lan" });
    await userEvent.click(within(form).getByRole("button", { name: "Save" }));

    expect(admin.editPrinter).toHaveBeenCalledWith(1, { host: "proxy.lan" });
    expect(await screen.findByRole("status")).toHaveTextContent("Saved P1S.");
    expect(within(card).queryByRole("form")).toBeNull();
  });

  it("an edit that fails stays open with the problem", async () => {
    admin.listPrinters.mockResolvedValue([printer()]);
    admin.editPrinter.mockRejectedValue(new ApiError(409, "another printer has this serial"));
    render(DevicesPage);

    const card = await screen.findByRole("article", { name: "P1S" });
    await userEvent.click(within(card).getByRole("button", { name: "Edit" }));
    const form = within(card).getByRole("form", { name: "Edit P1S" });
    await fill(form, { Serial: "OTHER", "Access code": "newcode9" });
    await userEvent.click(within(form).getByRole("button", { name: "Save" }));

    expect(admin.editPrinter).toHaveBeenCalledWith(1, { serial: "OTHER", access_code: "newcode9" });
    expect(await within(form).findByRole("alert")).toHaveTextContent("another printer");
    await userEvent.click(within(form).getByRole("button", { name: "Cancel" }));
    expect(within(card).queryByRole("form")).toBeNull();
  });

  it("tests the entered values and explains the result", async () => {
    admin.listPrinters.mockResolvedValue([printer({ access_code_set: false })]);
    admin.testPrinter
      .mockResolvedValueOnce({ result: "refused" })
      .mockResolvedValueOnce({ result: "ok" })
      .mockRejectedValueOnce(new ApiError(422, "enter the access code"));
    render(DevicesPage);

    const card = await screen.findByRole("article", { name: "P1S" });
    await userEvent.click(within(card).getByRole("button", { name: "Edit" }));
    const form = within(card).getByRole("form", { name: "Edit P1S" });
    expect(within(form).getByLabelText("Access code")).toHaveAttribute(
      "placeholder",
      "From the printer's screen",
    );
    await fill(form, { "Access code": "wrong" });
    await userEvent.click(within(form).getByRole("button", { name: "Test" }));
    expect(admin.testPrinter).toHaveBeenLastCalledWith(1, {
      host: undefined,
      port: undefined,
      access_code: "wrong",
    });
    expect(await within(form).findByRole("status")).toHaveTextContent("refused the access code");

    await fill(form, { Port: "1883", "Access code": "right" });
    await userEvent.click(within(form).getByRole("button", { name: "Test" }));
    expect(await within(form).findByText(/^Connected\./)).toBeInTheDocument();
    expect(admin.testPrinter).toHaveBeenLastCalledWith(1, {
      host: undefined,
      port: 1883,
      access_code: "right",
    });

    await fill(form, { "Access code": "" });
    await userEvent.click(within(form).getByRole("button", { name: "Test" }));
    expect(await within(form).findByRole("alert")).toHaveTextContent("enter the access code.");

    await fill(form, { Port: "x" });
    await userEvent.click(within(form).getByRole("button", { name: "Test" }));
    expect(within(form).getByRole("alert")).toHaveTextContent("port from 1 to 65535");
    expect(admin.editPrinter).not.toHaveBeenCalled();
  });

  it("removes a printer after confirming", async () => {
    admin.listPrinters.mockResolvedValueOnce([printer()]).mockResolvedValue([]);
    admin.removePrinter.mockResolvedValue(undefined);
    render(DevicesPage);

    const card = await screen.findByRole("article", { name: "P1S" });
    await userEvent.click(within(card).getByRole("button", { name: "Remove" }));
    expect(within(card).getByRole("group", { name: "Confirm removal" })).toHaveTextContent(
      "Its events and print jobs stay.",
    );
    await userEvent.click(within(card).getByRole("button", { name: "Cancel" }));
    expect(admin.removePrinter).not.toHaveBeenCalled();

    await userEvent.click(within(card).getByRole("button", { name: "Remove" }));
    await userEvent.click(within(card).getByRole("button", { name: "Remove" }));

    expect(admin.removePrinter).toHaveBeenCalledWith(1);
    expect(await screen.findByRole("status")).toHaveTextContent("Removed P1S.");
    expect(screen.queryByRole("article", { name: "P1S" })).toBeNull();
  });
});
