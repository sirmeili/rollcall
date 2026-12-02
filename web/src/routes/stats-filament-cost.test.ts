import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { FilamentCost, GroupUse, ProductUse, StatsOut } from "#lib/api/stats.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { costText } from "#lib/stats.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

const StatsPage = (await import("./stats/+page.svelte")).default;

function cost(known: number, unpriced = 0, provisional = false): FilamentCost {
  return { known_minor: known, unpriced_grams: unpriced, provisional };
}

function product(id: number, name: string, grams: number, spent: FilamentCost): ProductUse {
  return {
    product: { id, display_name: name, color_rgba: "000000FF" },
    grams_used: { grams, provisional: spent.provisional },
    filament_cost: spent,
  };
}

function group(name: string, grams: number, spent: FilamentCost): GroupUse {
  return { name, grams_used: { grams, provisional: spent.provisional }, filament_cost: spent };
}

function stats(fields: Partial<StatsOut> = {}): StatsOut {
  return {
    from: "2026-01-01",
    to: "2026-02-28",
    group: "month",
    grams_used: { grams: 1085, provisional: true },
    filament_cost: cost(1420, 85, true),
    spools_emptied: 1,
    periods: [
      {
        start: "2026-01-01",
        grams_used: { grams: 710, provisional: false },
        filament_cost: cost(1420),
        spools_emptied: 1,
      },
      {
        start: "2026-02-01",
        grams_used: { grams: 375, provisional: true },
        filament_cost: cost(0, 375, true),
        spools_emptied: 0,
      },
    ],
    by_product: [
      product(1, "Black PLA Basic", 710, cost(1420)),
      product(2, "White PETG HF", 290, cost(0, 290, true)),
      product(3, "Green PLA", 85, cost(0, 85)),
    ],
    by_line: [
      group("PLA Basic", 710, cost(1420)),
      group("PETG HF", 290, cost(0, 290, true)),
      group("PLA", 85, cost(0, 85)),
    ],
    by_material: [group("PLA", 795, cost(1420, 85)), group("PETG", 290, cost(0, 290, true))],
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

describe("filament cost text", () => {
  it("is the known cost plus the grams with no price, never $0 for missing prices", () => {
    expect(costText(cost(1420, 85))).toBe("$14.20 + 85 g with no price");
    expect(costText(cost(0, 85))).toBe("85 g with no price");
    expect(costText(cost(1420))).toBe("$14.20");
    expect(costText(cost(0))).toBe("$0.00");
  });

  it("says about when it may still change", () => {
    expect(costText(cost(900, 0, true))).toBe("about $9.00");
    expect(costText(cost(1420, 1050, true))).toBe("about $14.20 + 1,050 g with no price");
  });

  it("is in the household's currency", () => {
    session.user = { ...me("viewer"), currency: "EUR" };

    expect(costText(cost(1420))).toBe("€14.20");
  });
});

describe("filament cost on the Stats page", () => {
  it("shows the total and each period's cost", async () => {
    vi.stubGlobal("fetch", fakeFetch({ "GET /stats?group=month": stats() }));
    render(StatsPage);

    const totals = await screen.findByRole("region", { name: "Totals" });
    expect(within(totals).getByText("about $14.20 + 85 g with no price")).toBeTruthy();
    const table = screen.getByRole("table", { name: "Grams used and spools emptied per month" });
    const [, january, february] = within(table).getAllByRole("row");
    expect(within(january).getByText("$14.20")).toBeTruthy();
    expect(within(february).getByText("about 375 g with no price")).toBeTruthy();
  });

  it("shows use by product, and groups it by filament line or material", async () => {
    vi.stubGlobal("fetch", fakeFetch({ "GET /stats?group=month": stats() }));
    render(StatsPage);
    const user = userEvent.setup();

    const products = await screen.findByRole("table", { name: "Use by product" });
    const [, black, petg, green] = within(products).getAllByRole("row");
    expect(within(black).getByText("Black PLA Basic")).toBeTruthy();
    expect(within(black).getByText("710 g")).toBeTruthy();
    expect(within(black).getByText("$14.20")).toBeTruthy();
    expect(within(petg).getByText("about 290 g")).toBeTruthy();
    expect(within(petg).getByText("about 290 g with no price")).toBeTruthy();
    expect(within(green).getByText("Green PLA")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Filament line" }));

    const lines = screen.getByRole("table", { name: "Use by filament line" });
    expect(
      within(lines)
        .getAllByRole("row")
        .slice(1)
        .map((row) => row.querySelector("td")?.textContent?.trim()),
    ).toEqual(["PLA Basic", "PETG HF", "PLA"]);
    expect(screen.getByRole("button", { name: "Filament line" }).getAttribute("aria-pressed")).toBe(
      "true",
    );

    await user.click(screen.getByRole("button", { name: "Material" }));

    const materials = screen.getByRole("table", { name: "Use by material" });
    const [, pla] = within(materials).getAllByRole("row");
    expect(within(pla).getByText("PLA")).toBeTruthy();
    expect(within(pla).getByText("795 g")).toBeTruthy();
    expect(within(pla).getByText("$14.20 + 85 g with no price")).toBeTruthy();
    expect(screen.queryByRole("table", { name: "Use by product" })).toBeNull();
  });

  it("says when no product was used in the range", async () => {
    vi.stubGlobal(
      "fetch",
      fakeFetch({
        "GET /stats?group=month": stats({ by_product: [], by_line: [], by_material: [] }),
      }),
    );
    render(StatsPage);

    expect(await screen.findByText("No product was used in this range.")).toBeTruthy();
  });
});
