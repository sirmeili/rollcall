import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CurrentJob, JobRequest, PrinterNow, PrintJobOut } from "#lib/api/print-jobs.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { fakeFetch, me } from "../test/fixtures.ts";
import { request, row } from "../test/request-fixtures.ts";

const PrinterPage = (await import("./printer/+page.svelte")).default;

const CLIPS: JobRequest = {
  id: 39,
  title: "Cable clips",
  status: "queued",
  progress: { finished: 1, failed: 0, job_count: 6 },
};

function printer(id: number, name: string): PrinterNow {
  return {
    id,
    name,
    online: true,
    last_report_at: new Date().toISOString(),
    current_job: null,
    next_to_print: null,
  };
}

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

const JOBS = [
  job(1, "Clip plate", { request: CLIPS }),
  job(2, "Calibration cube"),
  job(3, "Bracket", { result: "end_not_seen", request: CLIPS }),
  job(4, "Lid", { result: null, ended_at: null }),
];

function serve(routes: Record<string, unknown> = {}) {
  const fetch = fakeFetch({
    "GET /printers/current-jobs": [printer(1, "P1S")],
    "GET /print-jobs": JOBS,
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

describe("Recent print jobs' linked requests", () => {
  it("names each job's request with its badge, or offers to link it", async () => {
    serve();
    render(PrinterPage);

    await screen.findByText("Clip plate");
    const linked = within(jobRow("Clip plate"));
    expect(linked.getByRole("link", { name: "#39 Cable clips" })).toHaveAttribute(
      "href",
      "/requests/39",
    );
    expect(linked.getByText("1 of 6 printed")).toBeTruthy();
    expect(linked.getByRole("button", { name: "Unlink" })).toBeTruthy();
    const lone = within(jobRow("Calibration cube"));
    expect(lone.getByRole("button", { name: "Link to a request" })).toBeTruthy();
    expect(lone.queryByRole("button", { name: "Unlink" })).toBeNull();
  });

  it("links a job to a Queued request, or one waiting on filament", async () => {
    const fetch = serve({
      "GET /requests?tab=active&status=queued&status=waiting_on_filament": [
        row({ id: 39, title: "Cable clips", status: "queued" }),
        row({ id: 42, title: "Hinge", status: "waiting_on_filament" }),
      ],
      "POST /requests/42/print-jobs": request({ id: 42 }),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    await user.click(
      within(jobRow("Calibration cube")).getByRole("button", { name: "Link to a request" }),
    );
    const dialog = await screen.findByRole("dialog", { name: "Link Calibration cube" });
    expect(within(dialog).getAllByRole("radio")).toHaveLength(2);
    await user.click(within(dialog).getByRole("radio", { name: /Hinge/ }));
    await user.click(within(dialog).getByRole("button", { name: "Link" }));

    expect(fetch.calls).toContainEqual({
      method: "POST",
      path: "/requests/42/print-jobs",
      body: { from_status: "waiting_on_filament", print_job_id: 2 },
    });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("unlinks a job from its request, naming the status it saw", async () => {
    const fetch = serve({
      "DELETE /requests/39/print-jobs/1?from_status=queued": request({ id: 39 }),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Clip plate");
    await user.click(within(jobRow("Clip plate")).getByRole("button", { name: "Unlink" }));

    expect(fetch.calls.map((call) => `${call.method} ${call.path}`)).toContain(
      "DELETE /requests/39/print-jobs/1?from_status=queued",
    );
  });
});

describe("The current job's request", () => {
  const RUNNING: CurrentJob = {
    id: 9,
    name: "Hinge plate",
    state: "printing",
    percent: 40,
    layer: 10,
    total_layers: 40,
    remaining_minutes: 30,
    slot: null,
    request: null,
  };

  function current(job: CurrentJob | null) {
    return { "GET /printers/current-jobs": [{ ...printer(1, "P1S"), current_job: job }] };
  }

  it("links an unlinked running job to a request from the printer's card", async () => {
    const fetch = serve({
      ...current(RUNNING),
      "GET /requests?tab=active&status=queued&status=waiting_on_filament": [
        row({ id: 42, title: "Hinge", status: "queued" }),
      ],
      "POST /requests/42/print-jobs": request({ id: 42 }),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    const card = await screen.findByRole("region", { name: "P1S" });
    await user.click(within(card).getByRole("button", { name: "Link to a request" }));
    const dialog = await screen.findByRole("dialog", { name: "Link Hinge plate" });
    await user.click(within(dialog).getByRole("radio", { name: /Hinge/ }));
    await user.click(within(dialog).getByRole("button", { name: "Link" }));

    expect(fetch.calls).toContainEqual({
      method: "POST",
      path: "/requests/42/print-jobs",
      body: { from_status: "queued", print_job_id: 9 },
    });
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("says why a link from the card was refused, keeping the dialog open", async () => {
    serve({
      ...current(RUNNING),
      "GET /requests?tab=active&status=queued&status=waiting_on_filament": [
        row({ id: 42, title: "Hinge", status: "queued" }),
      ],
      "POST /requests/42/print-jobs": new Response(
        JSON.stringify({
          detail: "This print job already belongs to a request. Reload to see it.",
        }),
        { status: 409 },
      ),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    const card = await screen.findByRole("region", { name: "P1S" });
    await user.click(within(card).getByRole("button", { name: "Link to a request" }));
    const dialog = await screen.findByRole("dialog", { name: "Link Hinge plate" });
    await user.click(within(dialog).getByRole("button", { name: "Link" }));

    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "This print job already belongs to a request.",
    );
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("says so when the requests to link to can't be read", async () => {
    serve({
      ...current(RUNNING),
      "GET /requests?tab=active&status=queued&status=waiting_on_filament": new Response(
        JSON.stringify({ detail: "Server error" }),
        { status: 500 },
      ),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    const card = await screen.findByRole("region", { name: "P1S" });
    await user.click(within(card).getByRole("button", { name: "Link to a request" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("offers no link for a job that has a request, or isn't recorded yet", async () => {
    serve(current({ ...RUNNING, request: CLIPS }));
    const { unmount } = render(PrinterPage);

    const linked = await screen.findByRole("region", { name: "P1S" });
    await within(linked).findByRole("link", { name: "#39 Cable clips" });
    expect(within(linked).queryByRole("button", { name: "Link to a request" })).toBeNull();
    unmount();

    serve(current({ ...RUNNING, id: null }));
    render(PrinterPage);
    const unrecorded = await screen.findByRole("region", { name: "P1S" });
    await within(unrecorded).findByText("Hinge plate");
    expect(within(unrecorded).queryByRole("button", { name: "Link to a request" })).toBeNull();
  });
});

describe("Recent print jobs' results", () => {
  it("corrects a result, settles an unseen end, and offers nothing while a job runs", async () => {
    const fetch = serve({
      "PUT /print-jobs/1/result": undefined,
      "PUT /print-jobs/3/result": undefined,
    });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Clip plate");
    await user.click(within(jobRow("Clip plate")).getByRole("button", { name: "Mark failed" }));
    await user.click(within(jobRow("Bracket")).getByRole("button", { name: "Mark finished" }));

    const corrections = fetch.calls.filter((call) => call.method === "PUT");
    expect(corrections).toEqual([
      { method: "PUT", path: "/print-jobs/1/result", body: { result: "failed" } },
      { method: "PUT", path: "/print-jobs/3/result", body: { result: "finished" } },
    ]);
    const running = within(jobRow("Lid"));
    expect(running.queryByRole("button", { name: /Mark/ })).toBeNull();
  });

  it("marks a corrected result", async () => {
    serve({ "GET /print-jobs": [job(1, "Clip plate", { result_corrected: true })] });
    render(PrinterPage);

    await screen.findByText("Clip plate");
    expect(within(jobRow("Clip plate")).getByText("Corrected")).toBeTruthy();
  });

  it("says why a fix was refused", async () => {
    serve({
      "PUT /print-jobs/1/result": new Response(
        JSON.stringify({ detail: "This request has changed. Reload to see it." }),
        { status: 409 },
      ),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Clip plate");
    await user.click(within(jobRow("Clip plate")).getByRole("button", { name: "Mark failed" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("This request has changed.");
  });

  it("offers the same fixes on a phone", async () => {
    viewport().phone = true;
    serve();
    render(PrinterPage);

    await screen.findByText("Clip plate");
    const linked = within(jobRow("Clip plate"));
    expect(linked.getByRole("button", { name: "Unlink" })).toBeTruthy();
    expect(linked.getByRole("button", { name: "Mark failed" })).toBeTruthy();
    expect(
      within(jobRow("Calibration cube")).getByRole("button", { name: "Link to a request" }),
    ).toBeTruthy();
  });
});
