import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CurrentJob, JobRequest, PrinterNow } from "#lib/api/print-jobs.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";
import { request, row } from "../test/request-fixtures.ts";

const PrinterPage = (await import("./printer/+page.svelte")).default;

const PRINTING: CurrentJob = {
  id: 7,
  name: "Cable clip",
  state: "printing",
  percent: 78,
  layer: 18,
  total_layers: 40,
  remaining_minutes: 6,
  slot: null,
  request: null,
};

function printer(id: number, name: string, fields: Partial<PrinterNow> = {}): PrinterNow {
  return {
    id,
    name,
    online: true,
    last_report_at: new Date().toISOString(),
    current_job: PRINTING,
    next_to_print: null,
    ...fields,
  };
}

const CLIPS: JobRequest = {
  id: 39,
  title: "Cable clips",
  status: "queued",
  progress: { finished: 2, failed: 1, job_count: 6 },
};

beforeEach(() => {
  session.user = me("editor");
});

afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
});

describe("Next to print on the Printer page", () => {
  it("shows each printer's Next to print request with its badge, or Nothing marked", async () => {
    const fetch = fakeFetch({
      "GET /printers/current-jobs": [
        printer(1, "P1S", { next_to_print: CLIPS }),
        printer(2, "X1C", { current_job: null }),
      ],
      "GET /print-jobs": [],
    });
    vi.stubGlobal("fetch", fetch);
    render(PrinterPage);

    const p1s = await screen.findByRole("region", { name: "P1S" });
    const link = within(p1s).getByRole("link", { name: "#39 Cable clips" });
    expect(link.getAttribute("href")).toBe("/requests/39");
    expect(within(p1s).getByText("2 of 6 printed").textContent).toBe("2 of 6 printed · 1 failed");
    const x1c = screen.getByRole("region", { name: "X1C" });
    expect(within(x1c).getByText("Nothing marked")).toBeTruthy();
  });

  it("names the request the current job is for", async () => {
    const fetch = fakeFetch({
      "GET /printers/current-jobs": [
        printer(1, "P1S", { current_job: { ...PRINTING, request: CLIPS } }),
      ],
      "GET /print-jobs": [],
    });
    vi.stubGlobal("fetch", fetch);
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    expect(within(panel).getByText(/^For/).textContent).toContain("#39 Cable clips");
    expect(within(panel).getByText("Nothing marked")).toBeTruthy();
  });

  it("marks a Queued request on a printer, with its job count", async () => {
    const fetch = fakeFetch({
      "GET /printers/current-jobs": [printer(1, "P1S", { next_to_print: CLIPS })],
      "GET /print-jobs": [],
      "GET /requests?tab=active&status=queued&status=waiting_on_filament": [
        row({ id: 39, title: "Cable clips", status: "queued", progress: CLIPS.progress }),
        row({ id: 41, title: "Wingspan insert", status: "queued" }),
        // Waiting on filament with no job in this attempt: it can't be marked.
        row({ id: 42, title: "Hinge", status: "waiting_on_filament" }),
      ],
      "POST /requests/41/next-to-print": request({ id: 41 }),
    });
    vi.stubGlobal("fetch", fetch);
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    await userEvent.click(within(panel).getByRole("button", { name: "Mark a request" }));
    const dialog = await screen.findByRole("dialog", { name: "Next to print on P1S" });
    expect(within(dialog).getAllByRole("radio")).toHaveLength(2);
    expect(within(dialog).getByText("Already next to print here")).toBeTruthy();
    expect(within(dialog).getByText("Replaces #39 Cable clips")).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("radio", { name: /Wingspan insert/ }));
    await userEvent.clear(within(dialog).getByLabelText("Job count"));
    await userEvent.type(within(dialog).getByLabelText("Job count"), "2");
    await userEvent.click(within(dialog).getByRole("button", { name: "Mark next to print" }));

    expect(fetch.calls).toContainEqual({
      method: "POST",
      path: "/requests/41/next-to-print",
      body: { from_status: "queued", printer_id: 1, job_count: 2 },
    });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("says why a mark was refused", async () => {
    const fetch = fakeFetch({
      "GET /printers/current-jobs": [printer(1, "P1S")],
      "GET /print-jobs": [],
      "GET /requests?tab=active&status=queued&status=waiting_on_filament": [
        row({ id: 41, title: "Wingspan insert", status: "queued" }),
      ],
      "POST /requests/41/next-to-print": new Response(
        JSON.stringify({ detail: "This request has changed. Reload to see it." }),
        { status: 409 },
      ),
    });
    vi.stubGlobal("fetch", fetch);
    render(PrinterPage);

    const panel = await screen.findByRole("region", { name: "P1S" });
    await userEvent.click(within(panel).getByRole("button", { name: "Mark a request" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Not started")).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("button", { name: "Mark next to print" }));

    expect(await within(dialog).findByRole("alert")).toHaveTextContent("This request has changed");
  });
});
