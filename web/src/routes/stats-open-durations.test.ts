import { render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { OpenDuration, OpenNowSpool, StatsOut } from "#lib/api/stats.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

const StatsPage = (await import("./stats/+page.svelte")).default;

const BLACK = { id: 1, display_name: "Black PLA Basic", color_rgba: "000000FF" };
const WHITE = { id: 2, display_name: "White PETG HF", color_rgba: "FFFFFFFF" };

function stats(open_durations: OpenDuration[], open_now: OpenNowSpool[]): StatsOut {
  return {
    from: "2026-01-01",
    to: "2026-03-31",
    group: "month",
    grams_used: { grams: 0, provisional: false },
    filament_cost: { known_minor: 0, unpriced_grams: 0, provisional: false },
    spools_emptied: 0,
    periods: [],
    by_product: [],
    by_line: [],
    by_material: [],
    by_person: [],
    open_durations,
    open_now,
  };
}

function load(found: StatsOut): void {
  vi.stubGlobal("fetch", fakeFetch({ "GET /stats?group=month": found }));
  render(StatsPage);
}

beforeEach(() => {
  viewport().phone = false;
  session.user = me("viewer");
});

afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
});

describe("how long spools stay open", () => {
  it("shows each product's median days from Opened to Empty with its spool count", async () => {
    load(
      stats(
        [
          { product: BLACK, median_days: 20, spools: 2 },
          { product: WHITE, median_days: 7.5, spools: 1 },
        ],
        [],
      ),
    );

    const table = await screen.findByRole("table", { name: "Median days open by product" });
    const [, black, white] = within(table).getAllByRole("row");
    expect(within(black).getByText("Black PLA Basic")).toBeTruthy();
    expect(within(black).getByText("20 days")).toBeTruthy();
    expect(within(black).getByText("2")).toBeTruthy();
    expect(within(white).getByText("7.5 days")).toBeTruthy();
    expect(within(white).getByText("1")).toBeTruthy();
  });

  it("lists the spools Open now, oldest first as the server sends them, with days open", async () => {
    load(
      stats(
        [],
        [
          {
            spool_id: 7,
            product: BLACK,
            location: "Dry box",
            opened_at: "2026-02-01T12:00:00Z",
            days_open: 1,
          },
          {
            spool_id: 9,
            product: WHITE,
            location: null,
            opened_at: "2026-03-15T12:00:00Z",
            days_open: 0,
          },
        ],
      ),
    );

    const table = await screen.findByRole("table", { name: "Spools open now" });
    const [, first, second] = within(table).getAllByRole("row");
    expect(
      within(first)
        .getByRole("link", { name: /Black PLA Basic/ })
        .getAttribute("href"),
    ).toBe("/spools/7");
    expect(within(first).getByText("#7")).toBeTruthy();
    expect(within(first).getByText("Dry box")).toBeTruthy();
    expect(within(first).getByText("1 day")).toBeTruthy();
    expect(within(second).getByText("White PETG HF")).toBeTruthy();
    expect(within(second).getByText("0 days")).toBeTruthy();
  });

  it("says when no spools were emptied in the range or none are open", async () => {
    load(stats([], []));

    expect(await screen.findByText("No spools were emptied in this range.")).toBeTruthy();
    expect(screen.getByText("No spools are open.")).toBeTruthy();
    expect(screen.queryByRole("table", { name: "Median days open by product" })).toBeNull();
    expect(screen.queryByRole("table", { name: "Spools open now" })).toBeNull();
  });
});
