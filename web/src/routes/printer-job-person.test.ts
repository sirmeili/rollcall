import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { JobRequest, PrinterNow, PrintJobOut } from "#lib/api/print-jobs.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

const PrinterPage = (await import("./printer/+page.svelte")).default;

const CLIPS: JobRequest = {
  id: 39,
  title: "Cable clips",
  status: "queued",
  progress: { finished: 1, failed: 0, job_count: 6 },
};

const PRINTER: PrinterNow = {
  id: 1,
  name: "P1S",
  online: true,
  last_report_at: new Date().toISOString(),
  current_job: null,
  next_to_print: null,
};

function job(id: number, name: string, overrides: Partial<PrintJobOut> = {}): PrintJobOut {
  return {
    id,
    printer_id: 1,
    printer_name: "P1S",
    name,
    started_at: new Date(Date.now() - id * 3_600_000).toISOString(),
    ended_at: new Date(Date.now() - id * 3_600_000 + 600_000).toISOString(),
    result: "finished",
    result_corrected: false,
    slots: [],
    request: null,
    person: null,
    collection: null,
    ...overrides,
  };
}

const SET_AT = "2026-12-01T15:30:00Z";

const JOBS = [
  job(1, "Clip plate", { request: CLIPS }),
  job(2, "Calibration cube"),
  job(3, "Bracket", {
    person: { user_id: 5, username: "sam", set_by: "eve", set_at: SET_AT },
  }),
];

const PEOPLE = [
  { id: 4, username: "eve" },
  { id: 5, username: "sam" },
];

function serve(routes: Record<string, unknown> = {}) {
  const fetch = fakeFetch({
    "GET /printers/current-jobs": [PRINTER],
    "GET /print-jobs": JOBS,
    "GET /print-jobs/people": PEOPLE,
    ...routes,
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

function jobRow(name: string): HTMLElement {
  return screen.getByText(name).closest("tr, li") as HTMLElement;
}

beforeEach(() => {
  session.user = me("editor");
});

afterEach(() => {
  session.user = null;
  viewport().phone = false;
  vi.unstubAllGlobals();
});

describe("A print job's person", () => {
  it("shows an unlinked job as Unassigned, or its person with who set it", async () => {
    serve();
    render(PrinterPage);

    await screen.findByText("Calibration cube");
    expect(within(jobRow("Calibration cube")).getByText("Unassigned")).toBeTruthy();
    const set = within(jobRow("Bracket"));
    expect(set.getByText("sam")).toBeTruthy();
    expect(set.getByText(/Set by eve/)).toBeTruthy();
  });

  it("offers no person on a job linked to a request", async () => {
    serve();
    render(PrinterPage);

    await screen.findByText("Clip plate");
    const linked = within(jobRow("Clip plate"));
    expect(linked.queryByText("Unassigned")).toBeNull();
    expect(linked.queryByRole("button", { name: /person/ })).toBeNull();
  });

  it("sets the person on an unlinked job", async () => {
    const fetch = serve({ "PUT /print-jobs/2/person": job(2, "Calibration cube") });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    await user.click(row.getByRole("button", { name: "Set person on Calibration cube" }));
    await user.selectOptions(await row.findByRole("combobox", { name: "Person" }), "sam");
    await user.click(row.getByRole("button", { name: "Save" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/print-jobs/2/person",
      body: { user_id: 5 },
    });
    expect(row.queryByRole("combobox", { name: "Person" })).toBeNull();
  });

  it("clears the person, back to Unassigned", async () => {
    const fetch = serve({ "PUT /print-jobs/3/person": job(3, "Bracket") });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Bracket");
    const row = within(jobRow("Bracket"));
    await user.click(row.getByRole("button", { name: "Change person on Bracket" }));
    expect(await row.findByRole("combobox", { name: "Person" })).toHaveValue("5");
    await user.click(row.getByRole("button", { name: "Clear" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/print-jobs/3/person",
      body: { user_id: null },
    });
  });

  it("cancels without saving", async () => {
    const fetch = serve();
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    await user.click(row.getByRole("button", { name: "Set person on Calibration cube" }));
    await row.findByRole("combobox", { name: "Person" });
    await user.click(row.getByRole("button", { name: "Cancel" }));

    expect(row.queryByRole("combobox", { name: "Person" })).toBeNull();
    expect(fetch.calls.some((call) => call.method === "PUT")).toBe(false);
  });

  it("says why setting the person was refused", async () => {
    serve({
      "PUT /print-jobs/2/person": new Response(
        JSON.stringify({
          detail: "the print job is linked to a print request, so it is its requester's",
        }),
        { status: 409 },
      ),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    await user.click(row.getByRole("button", { name: "Set person on Calibration cube" }));
    await user.selectOptions(await row.findByRole("combobox", { name: "Person" }), "sam");
    await user.click(row.getByRole("button", { name: "Save" }));

    expect(await row.findByRole("alert")).toHaveTextContent("linked to a print request");
  });

  it("says so when the people to choose from can't be read", async () => {
    serve({
      "GET /print-jobs/people": new Response(JSON.stringify({ detail: "Server error" }), {
        status: 500,
      }),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    await user.click(row.getByRole("button", { name: "Set person on Calibration cube" }));

    expect(await row.findByRole("alert")).toBeTruthy();
    expect(row.queryByRole("combobox", { name: "Person" })).toBeNull();
  });

  it("shows and sets the person on a phone", async () => {
    viewport().phone = true;
    serve();
    render(PrinterPage);

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    expect(row.getByText("Unassigned")).toBeTruthy();
    expect(row.getByRole("button", { name: "Set person on Calibration cube" })).toBeTruthy();
    expect(within(jobRow("Clip plate")).queryByText("Unassigned")).toBeNull();
  });
});
