import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { SlotUsage, SpoolUsage } from "#lib/api/job-usage.ts";
import type { PrinterNow, PrintJobOut } from "#lib/api/print-jobs.ts";
import type { RequestJob } from "#lib/api/requests.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { besideTexts, sourceText, usedText } from "#lib/job-usage.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";
import { request } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "41" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const PrinterPage = (await import("./printer/+page.svelte")).default;
const DetailPage = (await import("./requests/[id]/+page.svelte")).default;

const DANA = me("editor", { id: 3, username: "dana" });
const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });

function usage(fields: Partial<SlotUsage> = {}): SlotUsage {
  return {
    spool_id: 4,
    used_g: 50,
    source: "estimate",
    ams_g: 30,
    estimate_g: 50,
    corrected_by: null,
    corrected_at: null,
    ...fields,
  };
}

function spoolUsage(fields: Partial<SpoolUsage> = {}): SpoolUsage {
  return { ...usage(), product_name: "Gray PLA Basic", color_rgba: "8E9089FF", ...fields };
}

function job(id: number, slotUsage: SlotUsage | null, fields: Partial<PrintJobOut> = {}) {
  const found: PrintJobOut = {
    id,
    printer_id: 1,
    printer_name: "P1S",
    name: "Cable clip",
    started_at: "2026-11-18T09:20:00Z",
    ended_at: "2026-11-18T10:58:00Z",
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
        usage: slotUsage,
      },
    ],
    ...fields,
  };
  return found;
}

const P1S: PrinterNow = {
  id: 1,
  name: "P1S",
  online: true,
  last_report_at: null,
  current_job: null,
  next_to_print: null,
};

function requestJob(used: SpoolUsage[] | null): RequestJob {
  return {
    id: 7,
    name: "Cable clip",
    printer_name: "P1S",
    started_at: "2026-11-18T09:20:00Z",
    ended_at: "2026-11-18T10:58:00Z",
    result: "finished",
    result_corrected: false,
    usage: used,
    filament_cost: null,
  };
}

beforeEach(() => {
  viewport().phone = false;
});

afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
});

describe("a print job's grams", () => {
  it("say the figure used and its source, with the others beside it", () => {
    expect([usedText(usage()), sourceText(usage()), besideTexts(usage())]).toEqual([
      "50 g",
      "Estimate",
      ["AMS 30 g"],
    ]);
    // The AMS figure jumped up: 0 g used, and the measured -20 g shown beside.
    const jumped = usage({ used_g: 0, source: "ams", ams_g: -20, estimate_g: null });
    expect([usedText(jumped), sourceText(jumped), besideTexts(jumped)]).toEqual([
      "0 g",
      "AMS",
      ["AMS -20 g"],
    ]);
    const measured = usage({ used_g: 30, source: "ams", estimate_g: null });
    expect(besideTexts(measured)).toEqual([]);
    const unknown = usage({ used_g: null, source: "unknown", ams_g: null, estimate_g: null });
    expect([usedText(unknown), sourceText(unknown)]).toEqual(["—", "Unknown"]);
    const byHand = usage({ used_g: 65, source: "admin", corrected_by: "dana" });
    expect([sourceText(byHand), besideTexts(byHand)]).toEqual([
      "Set by dana",
      ["AMS 30 g", "Estimate 50 g"],
    ]);
    expect(sourceText(usage({ source: "admin" }))).toBe("Set by hand");
  });
});

describe("Recent print jobs on the Printer page", () => {
  beforeEach(() => {
    session.user = DANA;
  });

  it("shows each ended job's grams per spool, and none for a running one", async () => {
    const running = job(2, usage({ used_g: null, source: "unknown", ams_g: null }), {
      result: null,
      ended_at: null,
    });
    vi.stubGlobal(
      "fetch",
      fakeFetch({
        "GET /printers/current-jobs": [P1S],
        "GET /print-jobs": [running, job(1, usage())],
      }),
    );
    render(PrinterPage);

    const table = await screen.findByRole("table", { name: "Recent print jobs" });
    const [, runningRow, endedRow] = within(table).getAllByRole("row");
    expect(within(runningRow).queryByText("Unknown")).toBeNull();
    expect(within(endedRow).getByText("50 g")).toBeTruthy();
    expect(within(endedRow).getByText("Estimate")).toBeTruthy();
    expect(within(endedRow).getByText("AMS 30 g")).toBeTruthy();
  });

  it("lets an Editor correct a job's grams, then shows the hand figure", async () => {
    let shown = job(1, usage());
    const fetch = fakeFetch({
      "GET /printers/current-jobs": [P1S],
      "GET /print-jobs": () => [shown],
      "PUT /print-jobs/1/usage/4": (body: unknown) => {
        const grams = (body as { grams: number }).grams;
        shown = job(1, usage({ used_g: grams, source: "admin", corrected_by: "dana" }));
        return [spoolUsage({ used_g: grams, source: "admin", corrected_by: "dana" })];
      },
    });
    vi.stubGlobal("fetch", fetch);
    render(PrinterPage);
    const user = userEvent.setup();

    await user.click(
      await screen.findByRole("button", { name: "Correct grams on Gray PLA Basic" }),
    );
    const field = screen.getByLabelText("Grams used on Gray PLA Basic");
    await user.clear(field);
    await user.type(field, "65");
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Set by dana")).toBeTruthy();
    expect(screen.getByText("65 g")).toBeTruthy();
    expect(screen.getByText("Estimate 50 g")).toBeTruthy();
    expect(fetch.calls.find((c) => c.method === "PUT")?.body).toEqual({ grams: 65 });
  });

  it("says why a correction was refused, and Cancel puts the field away", async () => {
    vi.stubGlobal(
      "fetch",
      fakeFetch({
        "GET /printers/current-jobs": [P1S],
        "GET /print-jobs": [job(1, usage())],
        "PUT /print-jobs/1/usage/4": new Response(
          JSON.stringify({ detail: { problems: { grams: "Give 0 to 10,000 g." } } }),
          { status: 422 },
        ),
      }),
    );
    render(PrinterPage);
    const user = userEvent.setup();

    await user.click(
      await screen.findByRole("button", { name: "Correct grams on Gray PLA Basic" }),
    );
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect((await screen.findByRole("alert")).textContent).toContain("Give 0 to 10,000 g.");
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByLabelText("Grams used on Gray PLA Basic")).toBeNull();
  });

  it("says so when the spool is no longer the job's", async () => {
    vi.stubGlobal(
      "fetch",
      fakeFetch({
        "GET /printers/current-jobs": [P1S],
        "GET /print-jobs": [job(1, usage())],
        "PUT /print-jobs/1/usage/4": new Response(
          JSON.stringify({ detail: "the print job didn't use that spool" }),
          { status: 404 },
        ),
      }),
    );
    render(PrinterPage);
    const user = userEvent.setup();

    await user.click(
      await screen.findByRole("button", { name: "Correct grams on Gray PLA Basic" }),
    );
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect((await screen.findByRole("alert")).textContent).toBe(
      "Not found. It may have been removed.",
    );
  });
});

describe("a request's Print jobs", () => {
  it("shows a Requester each job's result, printer and when, without grams", async () => {
    session.user = SAM;
    const shown = request({
      status: "queued",
      print_jobs: [{ attempt: 1, jobs: [requestJob(null)] }],
    });
    vi.stubGlobal("fetch", fakeFetch({ "GET /requests/41": shown }));
    render(DetailPage);

    const jobs = await screen.findByRole("list", { name: "Attempt 1 print jobs" });
    expect(within(jobs).getByText("Finished")).toBeTruthy();
    expect(within(jobs).getByText(/P1S/)).toBeTruthy();
    expect(screen.queryByRole("list", { name: "Grams used" })).toBeNull();
    expect(screen.queryByText("50 g")).toBeNull();
  });

  it("shows an Editor the grams each job used on each spool", async () => {
    session.user = DANA;
    const shown = request({
      status: "queued",
      print_jobs: [{ attempt: 1, jobs: [requestJob([spoolUsage()])] }],
    });
    vi.stubGlobal("fetch", fakeFetch({ "GET /requests/41": shown }));
    render(DetailPage);

    const grams = await screen.findByRole("list", { name: "Grams used" });
    expect(within(grams).getByText("Gray PLA Basic")).toBeTruthy();
    expect(within(grams).getByText("50 g")).toBeTruthy();
    expect(within(grams).getByText("AMS 30 g")).toBeTruthy();
    expect(within(grams).queryByRole("button", { name: /Correct/ })).toBeNull();
  });

  it("lets an Editor correct a job's grams, then reads the request again", async () => {
    session.user = DANA;
    let used = spoolUsage();
    const fetch = fakeFetch({
      "GET /requests/41": () =>
        request({
          status: "queued",
          can_correct_usage: true,
          print_jobs: [{ attempt: 1, jobs: [requestJob([used])] }],
        }),
      "PUT /print-jobs/7/usage/4": () => {
        used = spoolUsage({ used_g: 40, source: "admin", corrected_by: "dana" });
        return [used];
      },
    });
    vi.stubGlobal("fetch", fetch);
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(
      await screen.findByRole("button", { name: "Correct grams on Gray PLA Basic" }),
    );
    const field = screen.getByLabelText("Grams used on Gray PLA Basic");
    await user.clear(field);
    await user.type(field, "40");
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("Set by dana")).toBeTruthy();
    expect(fetch.calls.filter((c) => c.path === "/requests/41")).toHaveLength(2);
  });
});
