import { render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CollectionRow } from "#lib/api/collections.ts";
import type { Me } from "#lib/api/types.ts";
import { setTimeZone } from "#lib/format.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { documentReloaded, me } from "../test/fixtures.ts";
import { row } from "../test/request-fixtures.ts";

const api = vi.hoisted(() => ({ listRequests: vi.fn(), listCollections: vi.fn() }));
vi.mock("#lib/api/requests.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/requests.ts")>()),
  listRequests: api.listRequests,
}));
vi.mock("#lib/api/collections.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/collections.ts")>()),
  listCollections: api.listCollections,
}));

const { session } = await import("#lib/auth/session.svelte.ts");
const ListPage = (await import("./requests/+page.svelte")).default;

const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });
const DANA = me("editor", { id: 3, username: "dana" });
const FRANK = me("admin", { id: 1, username: "frank", requester: true });
const OPEN = [
  "Submitted",
  "Approved",
  "Waiting on Filament",
  "Queued",
  "Printing",
  "Done",
  "Failed",
];

function signIn(user: Me): void {
  session.user = user;
  session.loaded = true;
}

const ACTIVE = { tab: "active", statuses: [], mine: false };

function lastQuery(): unknown {
  return api.listRequests.mock.lastCall?.[0];
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-18T15:00:00Z") });
  setTimeZone("UTC");
  viewport().phone = false;
  api.listRequests.mockResolvedValue([row()]);
  api.listCollections.mockResolvedValue([]);
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

describe("Requests list tabs", () => {
  it("opens on the Active tab and switches to Closed, newest move first", async () => {
    signIn(SAM);
    render(ListPage);

    const tabs = await screen.findByRole("group", { name: "Show" });
    expect(within(tabs).getByRole("button", { name: "Active" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(lastQuery()).toEqual(ACTIVE);
    expect(await screen.findByText(/^request · /)).toHaveTextContent(
      "1 request · Most urgent first, then by needed-by date, then oldest first",
    );

    api.listRequests.mockResolvedValue([row({ status: "picked_up" }), row({ id: 42 })]);
    await userEvent.click(within(tabs).getByRole("button", { name: "Closed" }));

    expect(within(tabs).getByRole("button", { name: "Closed" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(lastQuery()).toEqual({ ...ACTIVE, tab: "closed" });
    expect(await screen.findByText(/^requests · /)).toHaveTextContent(
      "2 requests · Most recently closed first",
    );
  });

  it("tells Editors how each tab is sorted", async () => {
    signIn(DANA);
    render(ListPage);

    expect(
      await screen.findByText("Print requests from everyone. Most urgent first."),
    ).toBeVisible();

    const tabs = screen.getByRole("group", { name: "Show" });
    await userEvent.click(within(tabs).getByRole("button", { name: "Closed" }));

    expect(
      screen.getByText("Print requests from everyone. Most recently closed first."),
    ).toBeVisible();
    expect(screen.queryByText(/Most urgent first/)).toBeNull();
  });

  it("gives a Requester no status filter and no Only mine", async () => {
    signIn(SAM);
    render(ListPage);

    await screen.findByRole("group", { name: "Show" });
    expect(screen.queryByRole("group", { name: "Filter by status" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Only mine" })).toBeNull();
  });

  it("lets Editors filter the Active tab by open statuses", async () => {
    signIn(DANA);
    render(ListPage);

    const filter = await screen.findByRole("group", { name: "Filter by status" });
    expect(
      within(filter)
        .getAllByRole("button")
        .map((b) => b.textContent?.trim()),
    ).toEqual(OPEN);
    expect(screen.queryByRole("button", { name: "Only mine" })).toBeNull();

    await userEvent.click(within(filter).getByRole("button", { name: "Queued" }));
    await userEvent.click(within(filter).getByRole("button", { name: "Failed" }));
    expect(within(filter).getByRole("button", { name: "Queued" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(lastQuery()).toEqual({ ...ACTIVE, statuses: ["queued", "failed"] });

    await userEvent.click(within(filter).getByRole("button", { name: "Queued" }));
    expect(lastQuery()).toEqual({ ...ACTIVE, statuses: ["failed"] });

    await userEvent.click(screen.getByRole("button", { name: "Closed" }));
    expect(screen.queryByRole("group", { name: "Filter by status" })).toBeNull();
    expect(lastQuery()).toEqual({ ...ACTIVE, tab: "closed" });
  });

  it("gives an Admin who is a Requester Only mine on both tabs", async () => {
    signIn(FRANK);
    render(ListPage);

    const mine = await screen.findByRole("button", { name: "Only mine" });
    await userEvent.click(mine);
    expect(mine).toHaveAttribute("aria-pressed", "true");
    expect(lastQuery()).toEqual({ ...ACTIVE, mine: true });

    await userEvent.click(screen.getByRole("button", { name: "Closed" }));
    expect(screen.getByRole("button", { name: "Only mine" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(lastQuery()).toEqual({ tab: "closed", statuses: [], mine: true });
  });
});

describe("Requests list after Back and Forward", () => {
  type Snap = { capture: () => unknown; restore: (value: unknown) => void };
  const snapshotOf = (component: unknown): Snap => (component as { snapshot: Snap }).snapshot;

  /** Leave the page as a user set it, and come back to a fresh copy restored from it. */
  async function comeBack(set: () => Promise<void>): Promise<void> {
    const left = render(ListPage);
    await set();
    const captured = snapshotOf(left.component).capture();
    left.unmount();
    api.listRequests.mockClear();

    const back = render(ListPage);
    snapshotOf(back.component).restore(captured);
  }

  const pressed = (name: string): HTMLElement => screen.getByRole("button", { name });

  it("brings back the status chips and Only mine, and the requests they pick", async () => {
    signIn(FRANK);
    api.listRequests.mockImplementation(async (query: { statuses: string[] }) =>
      query.statuses.includes("queued") ? [row({ id: 7, title: "Queued dice tower" })] : [row()],
    );

    await comeBack(async () => {
      const filter = await screen.findByRole("group", { name: "Filter by status" });
      await userEvent.click(within(filter).getByRole("button", { name: "Queued" }));
      await userEvent.click(screen.getByRole("button", { name: "Only mine" }));
    });

    expect(await screen.findByText("Queued dice tower")).toBeVisible();
    expect(screen.queryByText("Wingspan insert")).toBeNull();
    expect(pressed("Active")).toHaveAttribute("aria-pressed", "true");
    expect(pressed("Queued")).toHaveAttribute("aria-pressed", "true");
    expect(pressed("Failed")).toHaveAttribute("aria-pressed", "false");
    expect(pressed("Only mine")).toHaveAttribute("aria-pressed", "true");
    expect(lastQuery()).toEqual({ tab: "active", statuses: ["queued"], mine: true });
  });

  it("brings back the tab and its requests", async () => {
    signIn(DANA);
    api.listRequests.mockImplementation(async (query: { tab: string }) =>
      query.tab === "closed" ? [row({ id: 9, title: "Picked-up planter" })] : [row()],
    );

    await comeBack(async () => {
      await userEvent.click(await screen.findByRole("button", { name: "Closed" }));
    });

    expect(await screen.findByText("Picked-up planter")).toBeVisible();
    expect(screen.queryByText("Wingspan insert")).toBeNull();
    expect(pressed("Closed")).toHaveAttribute("aria-pressed", "true");
    expect(lastQuery()).toEqual({ ...ACTIVE, tab: "closed" });
  });

  const GIFTS: CollectionRow = {
    id: 8,
    name: "Gifts",
    owner: { id: 3, username: "dana" },
    last_activity: "2026-11-17T10:00:00Z",
    labels: [],
  };

  it("captures the collection chosen with the tab, the chips and Only mine", async () => {
    signIn(FRANK);
    api.listCollections.mockResolvedValue([GIFTS]);
    const { component } = render(ListPage);

    const filter = await screen.findByRole("combobox", { name: "Collection" });
    await userEvent.selectOptions(filter, "Gifts · dana");

    expect(component.snapshot.capture()).toEqual({
      tab: "active",
      statuses: [],
      mine: false,
      collection: 8,
    });
  });

  it("brings back the collection and the requests in it", async () => {
    signIn(DANA);
    api.listCollections.mockResolvedValue([GIFTS]);
    api.listRequests.mockImplementation(async (query: { collection?: number }) =>
      query.collection === 8 ? [row({ id: 11, title: "Gift box lid" })] : [row()],
    );

    await comeBack(async () => {
      const filter = await screen.findByRole("combobox", { name: "Collection" });
      await userEvent.selectOptions(filter, "Gifts · dana");
    });

    expect(await screen.findByText("Gift box lid")).toBeVisible();
    expect(screen.queryByText("Wingspan insert")).toBeNull();
    expect(await screen.findByRole("combobox", { name: "Collection" })).toHaveValue("8");
    expect(lastQuery()).toEqual({ ...ACTIVE, collection: 8 });
  });

  it("keeps chips picked on Active while another tab was shown", async () => {
    signIn(DANA);

    await comeBack(async () => {
      const filter = await screen.findByRole("group", { name: "Filter by status" });
      await userEvent.click(within(filter).getByRole("button", { name: "Printing" }));
      await userEvent.click(screen.getByRole("button", { name: "Closed" }));
    });

    await waitFor(() => expect(pressed("Closed")).toHaveAttribute("aria-pressed", "true"));
    expect(screen.queryByRole("group", { name: "Filter by status" })).toBeNull();

    await userEvent.click(pressed("Active"));
    expect(pressed("Printing")).toHaveAttribute("aria-pressed", "true");
    expect(lastQuery()).toEqual({ ...ACTIVE, statuses: ["printing"] });
  });

  it("starts a reload on Active, with no chips and Only mine off", async () => {
    signIn(FRANK);
    documentReloaded();

    await comeBack(async () => {
      await userEvent.click(await screen.findByRole("button", { name: "Closed" }));
      await userEvent.click(screen.getByRole("button", { name: "Only mine" }));
    });

    await screen.findByRole("group", { name: "Filter by status" });
    expect(pressed("Active")).toHaveAttribute("aria-pressed", "true");
    expect(pressed("Only mine")).toHaveAttribute("aria-pressed", "false");
    expect(api.listRequests.mock.calls.map(([query]) => query)).toEqual([ACTIVE]);
  });

  it("starts a fresh visit on Active, with no chips and Only mine off", async () => {
    signIn(FRANK);
    render(ListPage);

    const filter = await screen.findByRole("group", { name: "Filter by status" });
    expect(pressed("Active")).toHaveAttribute("aria-pressed", "true");
    for (const chip of within(filter).getAllByRole("button")) {
      expect(chip).toHaveAttribute("aria-pressed", "false");
    }
    expect(pressed("Only mine")).toHaveAttribute("aria-pressed", "false");
    expect(lastQuery()).toEqual(ACTIVE);
  });

  it("loads once for the restored filters, and a late answer for the defaults never replaces it", async () => {
    signIn(FRANK);
    let answerDefaults: (rows: unknown[]) => void = () => {};
    api.listRequests.mockImplementation((query: { mine: boolean }) =>
      query.mine
        ? Promise.resolve([row({ id: 8, title: "My own keychain" })])
        : new Promise((resolve) => (answerDefaults = resolve)),
    );

    await comeBack(async () => {
      await userEvent.click(await screen.findByRole("button", { name: "Only mine" }));
    });

    expect(await screen.findByText("My own keychain")).toBeVisible();
    // The fresh page asked for the defaults, then once for what was restored.
    expect(api.listRequests.mock.calls.map(([query]) => query)).toEqual([
      ACTIVE,
      { ...ACTIVE, mine: true },
    ]);

    answerDefaults([row()]);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.getByText("My own keychain")).toBeVisible();
    expect(screen.queryByText("Wingspan insert")).toBeNull();
  });
});

describe("Requests list empty states", () => {
  it.each([
    // The New request links: in the page head, and in an empty Active tab.
    [DANA, "active", "No active requests", 0],
    [FRANK, "active", "No active requests", 2],
    [SAM, "active", "You don't have any active requests", 2],
    [{ ...SAM, requester: false }, "active", "You don't have any active requests", 0],
    [DANA, "closed", "No closed requests", 0],
    [SAM, "closed", "You don't have any closed requests", 1],
  ])("explains an empty tab (%#)", async (user, tab, heading, links) => {
    signIn(user);
    api.listRequests.mockResolvedValue([]);
    render(ListPage);

    if (tab === "closed") {
      await userEvent.click(await screen.findByRole("button", { name: "Closed" }));
      await waitFor(() => expect(lastQuery()).toEqual({ ...ACTIVE, tab: "closed" }));
    }

    expect(await screen.findByRole("heading", { name: heading })).toBeVisible();
    expect(screen.queryAllByRole("link", { name: "New request" })).toHaveLength(links);
  });

  it("says when nothing matches the filters", async () => {
    signIn(FRANK);
    api.listRequests.mockResolvedValue([]);
    render(ListPage);

    await userEvent.click(await screen.findByRole("button", { name: "Only mine" }));

    expect(await screen.findByRole("heading", { name: "No matching requests" })).toBeVisible();
    expect(
      screen.getByText("Pick other statuses or turn off Only mine to see more."),
    ).toBeVisible();
  });
});
