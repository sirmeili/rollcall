import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StatsOut, StatsPeriod } from "#lib/api/stats.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { gramsText, periodLabel, STATS_NOTE } from "#lib/stats.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

const StatsPage = (await import("./stats/+page.svelte")).default;

function period(start: string, grams: number, provisional = false, emptied = 0): StatsPeriod {
  return {
    start,
    grams_used: { grams, provisional },
    filament_cost: { known_minor: 0, unpriced_grams: grams, provisional },
    spools_emptied: emptied,
  };
}

function stats(fields: Partial<StatsOut> = {}): StatsOut {
  return {
    from: "2026-01-01",
    to: "2026-03-31",
    group: "month",
    grams_used: { grams: 1400, provisional: true },
    filament_cost: { known_minor: 0, unpriced_grams: 1400, provisional: true },
    spools_emptied: 1,
    periods: [
      period("2026-01-01", 0),
      period("2026-02-01", 1000, false, 1),
      period("2026-03-01", 400, true),
    ],
    by_product: [],
    by_line: [],
    by_material: [],
    by_person: [],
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

describe("stats figures", () => {
  it("say about for a provisional figure", () => {
    expect(gramsText({ grams: 1050, provisional: true })).toBe("about 1,050 g");
    expect(gramsText({ grams: 750, provisional: false })).toBe("750 g");
  });

  it("name each period by its grouping", () => {
    expect(periodLabel("2026-03-01", "month")).toBe("Mar 2026");
    expect(periodLabel("2026-03-02", "week")).toBe("Week of Mar 2, 2026");
    expect(periodLabel("2026-03-02", "day")).toBe("Mar 2, 2026");
  });
});

describe("the Stats page", () => {
  it("shows the note, the totals, the chart and each period's counts", async () => {
    vi.stubGlobal("fetch", fakeFetch({ "GET /stats?group=month": stats() }));
    render(StatsPage);

    expect(await screen.findByText(STATS_NOTE)).toBeTruthy();
    expect(STATS_NOTE).toBe(
      "Figures for spools still open are estimates. When a spool is Empty, its print jobs " +
        "are adjusted to match its full weight, and changing a spool's price changes past costs.",
    );
    const totals = await screen.findByRole("region", { name: "Totals" });
    expect(within(totals).getByText("about 1,400 g")).toBeTruthy();
    expect(within(totals).getByText("1")).toBeTruthy();
    const chart = screen.getByRole("img", { name: "Grams used per month" });
    expect(chart.querySelectorAll(".bar")).toHaveLength(3);
    const table = screen.getByRole("table", { name: "Grams used and spools emptied per month" });
    const [, , february, march] = within(table).getAllByRole("row");
    expect(within(february).getByText("Feb 2026")).toBeTruthy();
    expect(within(february).getByText("1,000 g")).toBeTruthy();
    expect(within(march).getByText("about 400 g")).toBeTruthy();
    expect(within(march).getByText("0")).toBeTruthy();
    // The range the server chose fills the date fields.
    expect((screen.getByLabelText("From") as HTMLInputElement).value).toBe("2026-01-01");
    expect((screen.getByLabelText("To") as HTMLInputElement).value).toBe("2026-03-31");
  });

  it("groups by day, week or month over the range shown", async () => {
    const fetch = fakeFetch({
      "GET /stats?group=month": stats(),
      "GET /stats?from=2026-01-01&to=2026-03-31&group=week": stats({
        group: "week",
        periods: [period("2026-03-02", 30, true)],
      }),
    });
    vi.stubGlobal("fetch", fetch);
    render(StatsPage);
    const user = userEvent.setup();
    await screen.findByText("Feb 2026");

    await user.click(screen.getByRole("button", { name: "Week" }));

    expect(await screen.findByText("Week of Mar 2, 2026")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Week" }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("img", { name: "Grams used per week" })).toBeTruthy();
  });

  it("loads the range chosen", async () => {
    const fetch = fakeFetch({
      "GET /stats?group=month": stats(),
      "GET /stats?from=2026-02-01&to=2026-03-31&group=month": stats({
        from: "2026-02-01",
        periods: [period("2026-02-01", 10), period("2026-03-01", 20)],
      }),
    });
    vi.stubGlobal("fetch", fetch);
    render(StatsPage);
    const user = userEvent.setup();
    await screen.findByText("Feb 2026");

    const from = screen.getByLabelText("From");
    await user.clear(from);
    await user.type(from, "2026-02-01");
    await user.click(screen.getByRole("button", { name: "Show" }));

    expect(await screen.findByText("10 g")).toBeTruthy();
    expect(screen.queryByText("Jan 2026")).toBeNull();
  });

  it("says why a range was refused", async () => {
    vi.stubGlobal(
      "fetch",
      fakeFetch({
        "GET /stats?group=month": stats(),
        "GET /stats?from=2026-04-01&to=2026-03-31&group=month": new Response(
          JSON.stringify({
            detail: [
              {
                type: "value_error",
                loc: ["query", "from"],
                msg: "The first day must not be after the last.",
              },
            ],
          }),
          { status: 422 },
        ),
      }),
    );
    render(StatsPage);
    const user = userEvent.setup();
    await screen.findByText("Feb 2026");

    const from = screen.getByLabelText("From");
    await user.clear(from);
    await user.type(from, "2026-04-01");
    await user.click(screen.getByRole("button", { name: "Show" }));

    expect((await screen.findByRole("alert")).textContent).toContain(
      "The first day must not be after the last.",
    );
  });

  it("says when nothing was used in the range", async () => {
    vi.stubGlobal(
      "fetch",
      fakeFetch({
        "GET /stats?group=month": stats({
          grams_used: { grams: 0, provisional: false },
          spools_emptied: 0,
          periods: [period("2026-01-01", 0)],
        }),
      }),
    );
    render(StatsPage);

    expect(await screen.findByText("No filament used in this range.")).toBeTruthy();
  });
});
