import { render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FilamentCost, PersonUse, StatsOut } from "#lib/api/stats.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

const StatsPage = (await import("./stats/+page.svelte")).default;

function cost(known: number, unpriced = 0, provisional = false): FilamentCost {
  return { known_minor: known, unpriced_grams: unpriced, provisional };
}

function used(id: number | null, username: string, grams: number, spent: FilamentCost): PersonUse {
  return {
    person: id === null ? null : { id, username },
    grams_used: { grams, provisional: spent.provisional },
    filament_cost: spent,
  };
}

function stats(fields: Partial<StatsOut> = {}): StatsOut {
  return {
    from: "2026-01-01",
    to: "2026-01-31",
    group: "month",
    grams_used: { grams: 1335, provisional: true },
    filament_cost: cost(2420, 85, true),
    spools_emptied: 1,
    periods: [
      {
        start: "2026-01-01",
        grams_used: { grams: 1335, provisional: true },
        filament_cost: cost(2420, 85, true),
        spools_emptied: 1,
      },
    ],
    by_product: [],
    by_line: [],
    by_material: [],
    by_person: [
      used(1, "sam", 1000, cost(2000, 0, true)),
      used(2, "ann", 85, cost(0, 85)),
      used(null, "", 250, cost(420)),
    ],
    open_durations: [],
    open_now: [],
    ...fields,
  };
}

beforeEach(() => {
  viewport().phone = false;
  session.user = me("viewer");
});

afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
});

describe("each person's use on the Stats page", () => {
  it("lists each person's grams used and filament cost, with Unassigned as its own row", async () => {
    vi.stubGlobal("fetch", fakeFetch({ "GET /stats?group=month": stats() }));
    render(StatsPage);

    const table = await screen.findByRole("table", { name: "Each person's use" });
    const [, sam, ann, unassigned] = within(table).getAllByRole("row");
    expect(within(sam).getByText("sam")).toBeTruthy();
    expect(within(sam).getByText("about 1,000 g")).toBeTruthy();
    expect(within(sam).getByText("about $20.00")).toBeTruthy();
    expect(within(ann).getByText("ann")).toBeTruthy();
    expect(within(ann).getByText("85 g with no price")).toBeTruthy();
    expect(within(unassigned).getByText("Unassigned")).toBeTruthy();
    expect(within(unassigned).getByText("250 g")).toBeTruthy();
    expect(within(unassigned).getByText("$4.20")).toBeTruthy();
  });

  it("says when nobody used filament in the range", async () => {
    vi.stubGlobal("fetch", fakeFetch({ "GET /stats?group=month": stats({ by_person: [] }) }));
    render(StatsPage);

    expect(await screen.findByText("Nobody used filament in this range.")).toBeTruthy();
    expect(screen.queryByRole("table", { name: "Each person's use" })).toBeNull();
  });
});
