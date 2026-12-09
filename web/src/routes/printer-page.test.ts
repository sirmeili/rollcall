import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CurrentJob, PrinterNow, PrintJobOut } from "#lib/api/print-jobs.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { mayOpen } from "#lib/nav.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

const PrinterPage = (await import("./printer/+page.svelte")).default;

const minutesAgo = (n: number) => new Date(Date.now() - n * 60_000).toISOString();

const PRINTING: CurrentJob = {
  id: 7,
  name: "Cable clip",
  state: "printing",
  percent: 78,
  layer: 18,
  total_layers: 40,
  remaining_minutes: 6,
  slot: { ams_index: 0, tray_index: 0, color_rgba: "8E9089FF", product_name: "Gray PLA Basic" },
  request: null,
};

function printer(id: number, name: string, overrides: Partial<PrinterNow> = {}): PrinterNow {
  return {
    id,
    name,
    online: true,
    last_report_at: minutesAgo(0),
    current_job: PRINTING,
    next_to_print: null,
    ...overrides,
  };
}

function job(id: number, name: string, overrides: Partial<PrintJobOut> = {}): PrintJobOut {
  return {
    id,
    printer_id: 1,
    printer_name: "P1S",
    name,
    started_at: minutesAgo(60 * id),
    ended_at: minutesAgo(60 * id - 10),
    result: "finished",
    result_corrected: false,
    request: null,
    person: null,
    collection: null,
    slots: [
      {
        ams_index: 0,
        tray_index: 0,
        spool_id: 4,
        product_name: "Gray PLA Basic",
        color_rgba: "8E9089FF",
        usage: null,
      },
    ],
    ...overrides,
  };
}

const JOBS = [
  job(1, "Cable clip", { result: null, ended_at: null }),
  job(2, "Bracket", { printer_id: 2, printer_name: "X1C", result: "end_not_seen" }),
  job(3, "Lid", { result: "failed", slots: [] }),
];

function serve(printers: PrinterNow[], routes: Record<string, unknown> = {}) {
  const fetch = fakeFetch({
    "GET /printers/current-jobs": printers,
    "GET /print-jobs": JOBS,
    ...routes,
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

function rowTexts(table: HTMLElement): string[][] {
  return within(table)
    .getAllByRole("row")
    .slice(1)
    .map((row) =>
      within(row)
        .getAllByRole("cell")
        .map((cell) => cell.textContent?.trim() ?? ""),
    );
}

beforeEach(() => {
  session.user = me("editor");
});

afterEach(() => {
  session.user = null;
  viewport().phone = false;
  vi.unstubAllGlobals();
});

describe("the Printer page with one printer", () => {
  it("is one panel with the current job, then the recent jobs without a printer column", async () => {
    serve([printer(1, "P1S")]);
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    expect(within(panel).getByText("Online")).toBeTruthy();
    expect(within(panel).getByText("Cable clip")).toBeTruthy();
    expect(within(panel).getByText("Printing")).toBeTruthy();
    expect(within(panel).getByText("78%")).toBeTruthy();
    expect(within(panel).getByText("18 of 40")).toBeTruthy();
    expect(within(panel).getByText("6 min")).toBeTruthy();
    expect(within(panel).getByText("AMS 1, slot 1 · Gray PLA Basic")).toBeTruthy();

    const table = screen.getByRole("table", { name: "Recent print jobs" });
    expect(within(table).queryByRole("columnheader", { name: "Printer" })).toBeNull();
    expect(rowTexts(table).map((cells) => cells.slice(1, 3))).toEqual([
      ["Cable clip", "Printing"],
      ["Bracket", "End not seen"],
      ["Lid", "Failed"],
    ]);
    // Its slots, after the Request column (#355).
    expect(rowTexts(table)[2][4]).toBe("None");
    expect(screen.queryByRole("group", { name: "Printer" })).toBeNull();
  });

  it("names each state of the current job, and leaves out progress before it is known", async () => {
    const states = [
      ["preparing", "Preparing"],
      ["paused", "Paused"],
      ["finished", "Finished"],
      ["failed", "Failed"],
    ] as const;
    for (const [state, label] of states) {
      serve([printer(1, "P1S", { current_job: { ...PRINTING, state, percent: null } })]);
      const view = render(PrinterPage);
      const panel = await screen.findByRole("region", { name: "P1S" });
      expect(within(panel).getByText(label)).toBeTruthy();
      expect(within(panel).queryByText(/%$/)).toBeNull();
      view.unmount();
    }
  });

  it("says when no job has been reported, and when no slot is in use", async () => {
    serve([printer(1, "P1S", { current_job: null })], { "GET /print-jobs": [] });
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    expect(within(panel).getByText("No print job reported yet.")).toBeTruthy();
    expect(await screen.findByText("No print jobs yet.")).toBeTruthy();
  });

  it("says when no AMS slot is in use", async () => {
    serve([printer(1, "P1S", { current_job: { ...PRINTING, slot: null } })]);
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    expect(within(panel).getByText("No AMS slot in use")).toBeTruthy();
  });

  it("greys a printer whose link is down, with its last report", async () => {
    serve([printer(1, "P1S", { online: false, last_report_at: minutesAgo(12) })]);
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    expect(panel.classList.contains("down")).toBe(true);
    expect(within(panel).getByText("Last report 12 min ago")).toBeTruthy();
    expect(within(panel).queryByText("Online")).toBeNull();
  });

  it("lists the recent jobs as rows on a phone", async () => {
    viewport().phone = true;
    serve([printer(1, "P1S")]);
    render(PrinterPage);

    const list = await screen.findByRole("list", { name: "Recent print jobs" });
    const items = within(list).getAllByRole("listitem");
    expect(items).toHaveLength(3);
    expect(within(items[1]).getByText("End not seen")).toBeTruthy();
    expect(screen.queryByRole("table")).toBeNull();
  });

  it("shows what it knows of a job reported only in part", async () => {
    const sparse: CurrentJob = {
      id: null,
      name: null,
      state: "printing",
      percent: null,
      layer: null,
      total_layers: null,
      remaining_minutes: null,
      slot: { ams_index: 128, tray_index: 0, color_rgba: null, product_name: null },
      request: null,
    };
    const untracked = job(1, "", {
      name: null,
      slots: [
        {
          ams_index: 0,
          tray_index: 2,
          spool_id: null,
          product_name: null,
          color_rgba: null,
          usage: null,
        },
      ],
    });
    serve([printer(1, "P1S", { current_job: sparse, online: false, last_report_at: null })], {
      "GET /print-jobs": [untracked],
    });
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    expect(within(panel).getByText("No report yet")).toBeTruthy();
    expect(within(panel).getByText("Unnamed print job")).toBeTruthy();
    expect(within(panel).getAllByText("—")).toHaveLength(2);
    expect(within(panel).getByText("AMS HT 1")).toBeTruthy();
    const [row] = rowTexts(screen.getByRole("table", { name: "Recent print jobs" }));
    // Name, result, request (#355) and slots, before the fixes.
    expect(row.slice(1, 5)).toEqual(["Unnamed print job", "Finished", "None", "AMS 1, slot 3"]);
  });

  it("shows the layer alone when the total isn't known", async () => {
    serve([printer(1, "P1S", { current_job: { ...PRINTING, total_layers: null } })]);
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    expect(within(panel).getByText("18")).toBeTruthy();
  });
});

describe("the Printer page with several printers", () => {
  const PRINTERS = [
    printer(1, "P1S"),
    printer(2, "X1C", { current_job: { ...PRINTING, name: "Hinge", state: "paused" } }),
  ];

  it("shows a card per printer and one shared list with a printer column", async () => {
    serve(PRINTERS);
    render(PrinterPage);

    const cards = await screen.findByRole("list", { name: "Printers" });
    expect(
      within(cards)
        .getAllByRole("region")
        .map((r) => r.getAttribute("aria-label")),
    ).toEqual(["P1S", "X1C"]);
    const table = screen.getByRole("table", { name: "Recent print jobs" });
    expect(within(table).getByRole("columnheader", { name: "Printer" })).toBeTruthy();
    expect(rowTexts(table).map((cells) => cells.slice(1, 3))).toEqual([
      ["P1S", "Cable clip"],
      ["X1C", "Bracket"],
      ["P1S", "Lid"],
    ]);
  });

  it("filters the recent jobs by printer", async () => {
    const fetch = serve(PRINTERS, {
      "GET /print-jobs?printer_id=2": [JOBS[1]],
    });
    render(PrinterPage);
    const filter = await screen.findByRole("group", { name: "Printer" });

    await userEvent.click(within(filter).getByRole("button", { name: "X1C" }));

    const table = screen.getByRole("table", { name: "Recent print jobs" });
    await vi.waitFor(() => expect(rowTexts(table)).toHaveLength(1));
    expect(rowTexts(table)[0][2]).toBe("Bracket");
    expect(fetch.calls.map((c) => c.path)).toContain("/print-jobs?printer_id=2");
    expect(within(filter).getByRole("button", { name: "X1C" }).getAttribute("aria-pressed")).toBe(
      "true",
    );

    await userEvent.click(within(filter).getByRole("button", { name: "All printers" }));
    await vi.waitFor(() => expect(rowTexts(table)).toHaveLength(3));
  });

  it("greys only the printer whose link is down", async () => {
    serve([PRINTERS[0], { ...PRINTERS[1], online: false, last_report_at: minutesAgo(90) }]);
    render(PrinterPage);

    const x1c = await screen.findByRole("region", { name: "X1C" });
    expect(x1c.classList.contains("down")).toBe(true);
    expect(within(x1c).getByText("Last report 1 h ago")).toBeTruthy();
    expect(screen.getByRole("region", { name: "P1S" }).classList.contains("down")).toBe(false);
  });
});

describe("the Printer page", () => {
  it("says when there are no printers", async () => {
    serve([], { "GET /print-jobs": [] });
    render(PrinterPage);

    expect(await screen.findByText(/No printers yet/)).toBeTruthy();
  });

  it("shows why it could not load", async () => {
    vi.stubGlobal(
      "fetch",
      fakeFetch({
        "GET /printers/current-jobs": new Response(JSON.stringify({ detail: "down" }), {
          status: 500,
        }),
        "GET /print-jobs": JOBS,
      }),
    );
    render(PrinterPage);

    expect(await screen.findByRole("alert")).toBeTruthy();
  });

  it("is for Editors and Admins, never Viewers", () => {
    expect(mayOpen(me("viewer"), "/printer")).toBe(false);
    expect(mayOpen(me("editor"), "/printer")).toBe(true);
    expect(mayOpen(me("admin"), "/printer")).toBe(true);
  });
});
