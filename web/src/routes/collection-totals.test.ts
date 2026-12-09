import { render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Collection, CollectionTotals } from "#lib/api/collections.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { jobTotals, NO_TOTALS } from "../test/collection-fixtures.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

// A collection's totals (#420) on the Collection page: grams used and filament cost of the
// print jobs put in directly, of its requests' print jobs, and both together.

const nav = vi.hoisted(() => ({
  page: { params: { id: "7" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const CollectionPage = (await import("./collections/[id]/+page.svelte")).default;

function collection(totals: CollectionTotals): Collection {
  return {
    id: 7,
    name: "Sensor holders",
    description: "",
    owner: { id: 2, username: "sam" },
    created_at: "2026-12-01T10:00:00Z",
    last_activity: "2026-12-07T10:00:00Z",
    can_edit: true,
    can_change_owner: false,
    requests: [],
    print_jobs: [],
    totals,
    labels: [],
  };
}

/** The totals table's row with the heading, as its cells' text. */
async function row(heading: string): Promise<string[]> {
  const table = await screen.findByRole("table", { name: "Totals" });
  const found = within(table).getByRole("rowheader", { name: heading }).closest("tr");
  return within(found as HTMLElement)
    .getAllByRole("cell")
    .map((cell) => cell.textContent?.trim() ?? "");
}

function show(totals: CollectionTotals): void {
  vi.stubGlobal("fetch", fakeFetch({ "GET /collections/7": collection(totals) }));
  render(CollectionPage);
}

beforeEach(() => {
  session.user = me("viewer", { requester: true });
  session.loaded = true;
});

afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("Collection page's totals", () => {
  it("splits print jobs put in directly from requests' print jobs, with the total", async () => {
    show({
      direct: jobTotals(15, 30),
      requests: jobTotals(150, 300),
      total: jobTotals(165, 330),
    });

    expect(await row("Print jobs put in directly")).toEqual(["15 g", "$0.30"]);
    expect(await row("Requests' print jobs")).toEqual(["150 g", "$3.00"]);
    expect(await row("Total")).toEqual(["165 g", "$3.30"]);
  });

  it("says at least, and how many print jobs have no price", async () => {
    show({
      direct: jobTotals(200, 300, { unpriced_jobs: 2 }),
      requests: jobTotals(50, 100, { unpriced_jobs: 1 }),
      total: jobTotals(250, 400, { unpriced_jobs: 3 }),
    });

    expect(await row("Print jobs put in directly")).toEqual([
      "200 g",
      "at least $3.00 · 2 print jobs with no price",
    ]);
    expect(await row("Requests' print jobs")).toEqual([
      "50 g",
      "at least $1.00 · 1 print job with no price",
    ]);
    expect(await row("Total")).toEqual(["250 g", "at least $4.00 · 3 print jobs with no price"]);
  });

  it('shows "about" while a spool is still Open', async () => {
    show({
      direct: jobTotals(15, 30, { provisional: true }),
      requests: jobTotals(150, 300),
      total: jobTotals(165, 330, { provisional: true }),
    });

    expect(await row("Print jobs put in directly")).toEqual(["about 15 g", "about $0.30"]);
    expect(await row("Requests' print jobs")).toEqual(["150 g", "$3.00"]);
    expect(await row("Total")).toEqual(["about 165 g", "about $3.30"]);
  });

  it("totals nothing for an empty collection", async () => {
    show(NO_TOTALS);

    expect(await row("Total")).toEqual(["0 g", "$0.00"]);
  });
});
