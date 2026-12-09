import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CollectionRow, FilteredTotals } from "#lib/api/collections.ts";
import type { Me } from "#lib/api/types.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { flush, jobTotals, later, NO_TOTALS, serverTrouble } from "../test/collection-fixtures.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

// The Collections page's filters and totals (#422): labels (all of them), an Owner filter for
// Editors and Admins (Me, Everyone broken down by owner, or one user), and the totals of the
// matching collections.

vi.mock("$app/navigation", () => ({ goto: vi.fn() }));

const ListPage = (await import("./collections/+page.svelte")).default;

const SAM = me("viewer", { id: 2, username: "sam", requester: true });
const DANA = me("editor", { id: 3, username: "dana" });

function row(overrides: Partial<CollectionRow> = {}): CollectionRow {
  return {
    id: 7,
    name: "Scarf",
    owner: { id: 2, username: "sam" },
    last_activity: "2026-12-07T10:00:00Z",
    labels: ["Gifts", "Winnie"],
    ...overrides,
  };
}

function totals(grams: number, knownMinor: number): FilteredTotals["totals"] {
  return {
    direct: jobTotals(grams, knownMinor),
    requests: jobTotals(0, 0),
    total: jobTotals(grams, knownMinor),
  };
}

const NONE: FilteredTotals = { totals: NO_TOTALS, owners: [] };

function show(user: Me, routes: Record<string, unknown>) {
  session.user = user;
  session.loaded = true;
  const fetch = fakeFetch(routes);
  vi.stubGlobal("fetch", fetch);
  render(ListPage);
  return fetch;
}

/** The named table's row with the heading, as its cells' text. */
function cells(table: string, heading: string): string[] {
  const found = within(screen.getByRole("table", { name: table }))
    .getByRole("rowheader", { name: heading })
    .closest("tr") as HTMLElement;
  return within(found)
    .getAllByRole("cell")
    .map((cell) => cell.textContent?.trim() ?? "");
}

/** The labels the filter's type-ahead offers. */
function offered(): (string | null)[] {
  return [...document.querySelectorAll("#label-filter-options option")].map((option) =>
    option.getAttribute("value"),
  );
}

async function filterBy(label: string): Promise<void> {
  const user = userEvent.setup();
  await user.type(screen.getByRole("combobox", { name: "Filter by label" }), label);
  await user.click(screen.getByRole("button", { name: "Filter" }));
}

afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("Collections page's label filter", () => {
  it("totals a Requester's collections, with no Owner filter", async () => {
    show(SAM, {
      "GET /collections": [row()],
      "GET /collections/totals": { totals: totals(15, 30), owners: [] },
    });

    expect(await screen.findByRole("table", { name: "Totals" })).toBeVisible();
    expect(cells("Totals", "Total")).toEqual(["15 g", "$0.30"]);
    expect(screen.queryByRole("combobox", { name: "Owner" })).toBeNull();
  });

  it("filters by every label chosen, and totals the matching collections", async () => {
    const fetch = show(SAM, {
      "GET /collections": [row(), row({ id: 8, name: "Vase", labels: ["Gifts"] })],
      "GET /collections/totals": { totals: totals(50, 100), owners: [] },
      "GET /collections?label=Winnie": [row(), row({ id: 9, name: "Desk", labels: ["Winnie"] })],
      "GET /collections/totals?label=Winnie": { totals: totals(30, 60), owners: [] },
      "GET /collections?label=Winnie&label=Gifts": [row()],
      "GET /collections/totals?label=Winnie&label=Gifts": { totals: totals(10, 20), owners: [] },
      "GET /collections?label=Gifts": [row(), row({ id: 8, name: "Vase", labels: ["Gifts"] })],
      "GET /collections/totals?label=Gifts": { totals: totals(50, 100), owners: [] },
    });
    await screen.findByRole("list", { name: "Collections" });

    await filterBy("Winnie");
    expect(await screen.findByRole("link", { name: "Desk" })).toBeVisible();
    expect(cells("Totals", "Total")).toEqual(["30 g", "$0.60"]);

    await filterBy("Gifts");
    await vi.waitFor(() => expect(cells("Totals", "Total")).toEqual(["10 g", "$0.20"]));
    const links = within(screen.getByRole("list", { name: "Collections" })).getAllByRole("link");
    expect(links.map((link) => link.textContent)).toEqual(["Scarf"]);

    await userEvent.setup().click(screen.getByRole("button", { name: "Remove the Winnie filter" }));
    expect(await screen.findByRole("link", { name: "Vase" })).toBeVisible();
    expect(fetch.calls.map((call) => call.path)).toContain("/collections/totals?label=Gifts");
  });

  it("offers labels on the collections the person can see as they type", async () => {
    show(SAM, {
      "GET /collections": [row()],
      "GET /collections/totals": NONE,
      "GET /collections/labels?prefix=Wi": ["Winnie", "Wizards"],
      "GET /collections/labels?prefix=W": ["Winnie", "Wizards", "Work"],
    });
    await screen.findByRole("list", { name: "Collections" });

    await userEvent.setup().type(screen.getByRole("combobox", { name: "Filter by label" }), "Wi");

    await vi.waitFor(() => expect(offered()).toEqual(["Winnie", "Wizards"]));
  });

  it("keeps the list when the totals don't load", async () => {
    show(SAM, {
      "GET /collections": [row()],
      "GET /collections/totals": new Response(JSON.stringify({ detail: "Server trouble" }), {
        status: 500,
      }),
    });

    expect(await screen.findByText("The totals didn't load: Server trouble.")).toBeVisible();
    expect(screen.getByRole("link", { name: "Scarf" })).toBeVisible();
    expect(screen.queryByRole("table", { name: "Totals" })).toBeNull();
  });

  it("says so when no collection has every label", async () => {
    show(SAM, {
      "GET /collections": [row()],
      "GET /collections/totals": NONE,
      "GET /collections?label=Nobody": [],
      "GET /collections/totals?label=Nobody": NONE,
    });
    await screen.findByRole("list", { name: "Collections" });

    await filterBy("Nobody");

    expect(await screen.findByText("No collections have every one of these labels.")).toBeVisible();
    expect(screen.queryByText("No collections yet")).toBeNull();
  });
});

describe("Collections page's Owner filter", () => {
  const PEOPLE = [
    { id: 2, username: "sam" },
    { id: 3, username: "dana" },
  ];

  it("starts an Editor or Admin at their own collections", async () => {
    for (const user of [DANA, me("admin", { id: 1, username: "frank" })]) {
      const fetch = show(user, {
        "GET /print-jobs/people": PEOPLE,
        "GET /collections?owner=me": [row({ owner: { id: user.id, username: user.username } })],
        "GET /collections/totals?owner=me": NONE,
      });

      expect(await screen.findByRole("link", { name: "Scarf" })).toBeVisible();
      expect(screen.getByRole("combobox", { name: "Owner" })).toHaveDisplayValue("Me");
      expect(fetch.calls.map((call) => call.path)).not.toContain("/collections");
      cleanup();
    }
  });

  it("breaks Everyone's totals down by owner, and narrows to one user", async () => {
    show(DANA, {
      "GET /print-jobs/people": PEOPLE,
      "GET /collections?owner=me": [],
      "GET /collections/totals?owner=me": NONE,
      "GET /collections?label=Winnie&owner=me": [],
      "GET /collections/totals?label=Winnie&owner=me": NONE,
      "GET /collections?label=Winnie&owner=everyone": [
        row(),
        row({ id: 8, name: "Old scarf", owner: null }),
      ],
      "GET /collections/totals?label=Winnie&owner=everyone": {
        totals: totals(11, 22),
        owners: [
          { owner: { id: 2, username: "sam" }, totals: totals(10, 20) },
          { owner: null, totals: totals(1, 2) },
        ],
      },
      "GET /collections?label=Winnie&owner=2": [row()],
      "GET /collections/totals?label=Winnie&owner=2": { totals: totals(10, 20), owners: [] },
    });
    const user = userEvent.setup();
    await screen.findByText("No collections yet");
    await filterBy("Winnie");

    await user.selectOptions(screen.getByRole("combobox", { name: "Owner" }), "Everyone");

    expect(await screen.findByRole("table", { name: "Totals by owner" })).toBeVisible();
    expect(cells("Totals by owner", "sam")).toEqual(["10 g", "$0.20"]);
    expect(cells("Totals by owner", "No owner")).toEqual(["1 g", "$0.02"]);
    expect(cells("Totals", "Total")).toEqual(["11 g", "$0.22"]);

    await user.selectOptions(screen.getByRole("combobox", { name: "Owner" }), "sam");

    await vi.waitFor(() => expect(cells("Totals", "Total")).toEqual(["10 g", "$0.20"]));
    expect(screen.queryByRole("table", { name: "Totals by owner" })).toBeNull();
    expect(screen.getAllByRole("link").map((link) => link.textContent)).toEqual(["Scarf"]);
  });

  it("still offers Me and Everyone when the people can't be loaded", async () => {
    show(DANA, {
      "GET /collections?owner=me": [],
      "GET /collections/totals?owner=me": NONE,
    });
    await screen.findByText("No collections yet");

    const owner = screen.getByRole("combobox", { name: "Owner" });
    expect(
      within(owner)
        .getAllByRole("option")
        .map((o) => o.textContent),
    ).toEqual(["Me", "Everyone"]);
  });
});

describe("Collections page's label filter, typed in", () => {
  it("adds a label once, whatever its case", async () => {
    const fetch = show(SAM, {
      "GET /collections": [row()],
      "GET /collections/totals": NONE,
      "GET /collections?label=Winnie": [row()],
      "GET /collections/totals?label=Winnie": NONE,
    });
    await screen.findByRole("list", { name: "Collections" });

    await filterBy("Winnie");
    await screen.findByRole("list", { name: "Label filters" });
    await filterBy("winnie");

    const pills = within(screen.getByRole("list", { name: "Label filters" })).getAllByRole(
      "listitem",
    );
    expect(pills.map((pill) => pill.querySelector("span")?.textContent)).toEqual(["Winnie"]);
    expect(screen.getByRole("combobox", { name: "Filter by label" })).toHaveValue("");
    expect(fetch.calls.map((call) => call.path)).not.toContain("/collections?label=winnie");
  });

  it("adds nothing when only spaces are submitted", async () => {
    const fetch = show(SAM, {
      "GET /collections": [row()],
      "GET /collections/totals": NONE,
    });
    await screen.findByRole("list", { name: "Collections" });
    const input = screen.getByRole("combobox", { name: "Filter by label" });
    await userEvent.setup().type(input, "   ");

    await fireEvent.submit(input.closest("form") as HTMLFormElement);

    expect(screen.queryByRole("list", { name: "Label filters" })).toBeNull();
    expect(fetch.calls.filter((call) => call.path.startsWith("/collections?"))).toEqual([]);
  });

  it("keeps the latest look-up's labels when earlier ones answer late", async () => {
    const first = later();
    const second = later();
    show(SAM, {
      "GET /collections": [row()],
      "GET /collections/totals": NONE,
      "GET /collections/labels?prefix=W": first.answer,
      "GET /collections/labels?prefix=Wi": second.answer,
      "GET /collections/labels?prefix=Win": ["Winnie"],
    });
    await screen.findByRole("list", { name: "Collections" });

    await userEvent.setup().type(screen.getByRole("combobox", { name: "Filter by label" }), "Win");
    await vi.waitFor(() => expect(offered()).toEqual(["Winnie"]));
    first.settle(["Wardrobe"]);
    second.settle(serverTrouble());
    await flush();

    expect(offered()).toEqual(["Winnie"]);
  });
});

describe("Collections page while the filters change", () => {
  it("shows no failure from a look-up the filter has moved on from", async () => {
    const list = later();
    const sums = later();
    show(SAM, {
      "GET /collections": list.answer,
      "GET /collections/totals": sums.answer,
      "GET /collections?label=Gifts": [row()],
      "GET /collections/totals?label=Gifts": { totals: totals(15, 30), owners: [] },
    });

    await filterBy("Gifts");
    expect(await screen.findByRole("link", { name: "Scarf" })).toBeVisible();
    list.settle(serverTrouble());
    sums.settle(serverTrouble());
    await flush();

    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByText(/The totals didn't load/)).toBeNull();
    expect(cells("Totals", "Total")).toEqual(["15 g", "$0.30"]);
  });

  it("shows the list while its totals are still loading", async () => {
    show(SAM, {
      "GET /collections": [row()],
      "GET /collections/totals": later().answer,
    });

    expect(await screen.findByRole("link", { name: "Scarf" })).toBeVisible();
    expect(screen.queryByRole("table", { name: "Totals" })).toBeNull();
    expect(screen.queryByText(/The totals didn't load/)).toBeNull();
  });
});
