import { fireEvent, render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CollectedJob, Collection, CollectionRow } from "#lib/api/collections.ts";
import type { PrinterNow, PrintJobOut } from "#lib/api/print-jobs.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { NO_TOTALS } from "../test/collection-fixtures.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

// Print jobs put in a collection directly (#419): on the Collection page, and "Put in
// collection" on the Printer page's Recent print jobs.

const nav = vi.hoisted(() => ({
  page: { params: { id: "7" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const CollectionPage = (await import("./collections/[id]/+page.svelte")).default;
const PrinterPage = (await import("./printer/+page.svelte")).default;

function collected(id: number, name: string, overrides: Partial<CollectedJob> = {}): CollectedJob {
  return {
    id,
    printer_name: "P1S",
    name,
    started_at: "2026-12-05T10:00:00Z",
    ended_at: "2026-12-05T11:00:00Z",
    result: "finished",
    grams_used: { grams: 42, provisional: true },
    ...overrides,
  };
}

function collection(overrides: Partial<Collection> = {}): Collection {
  return {
    id: 7,
    name: "Sensor holders",
    description: "",
    owner: { id: 2, username: "sam" },
    created_at: "2026-12-01T10:00:00Z",
    last_activity: "2026-12-07T10:00:00Z",
    can_edit: true,
    can_change_owner: true,
    requests: [],
    print_jobs: [],
    totals: NO_TOTALS,
    labels: [],
    ...overrides,
  };
}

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

const ROWS: CollectionRow[] = [
  {
    id: 7,
    name: "Sensor holders",
    owner: { id: 2, username: "sam" },
    last_activity: "",
    labels: [],
  },
  { id: 8, name: "Gifts", owner: null, last_activity: "", labels: [] },
];

const JOBS = [
  job(1, "Clip plate", {
    request: { id: 39, title: "Cable clips", status: "queued", progress: null },
  }),
  job(2, "Calibration cube"),
  job(3, "Bracket v2", { collection: { id: 7, name: "Sensor holders", owner: "sam" } }),
  job(4, "Still printing", { ended_at: null, result: null }),
];

function serve(routes: Record<string, unknown> = {}) {
  const fetch = fakeFetch({
    "GET /printers/current-jobs": [PRINTER],
    "GET /print-jobs": JOBS,
    "GET /collections": ROWS,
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
  session.loaded = true;
  nav.page.params = { id: "7" };
});

afterEach(() => {
  session.user = null;
  viewport().phone = false;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("Collection page's print jobs", () => {
  it("lists each with its printer, name, date, result and grams used", async () => {
    serve({
      "GET /collections/7": collection({
        print_jobs: [
          collected(3, "Bracket v2"),
          collected(2, "Bracket v1", {
            result: "failed",
            grams_used: { grams: 12, provisional: false },
          }),
        ],
      }),
    });
    render(CollectionPage);

    const list = await screen.findByRole("table", { name: "Print jobs" });
    const [, v2, v1] = within(list).getAllByRole("row");
    expect(within(v2).getByText("Bracket v2")).toBeTruthy();
    expect(within(v2).getByText("P1S")).toBeTruthy();
    expect(within(v2).getByText(/Dec 5/)).toBeTruthy();
    expect(within(v2).getByText("Finished")).toBeTruthy();
    expect(within(v2).getByText("about 42 g")).toBeTruthy();
    expect(within(v1).getByText("Failed")).toBeTruthy();
    expect(within(v1).getByText("12 g")).toBeTruthy();
  });

  it("calls a print job without a name an Unnamed print job", async () => {
    serve({
      "GET /collections/7": collection({ print_jobs: [collected(3, "", { name: null })] }),
    });
    render(CollectionPage);

    const list = await screen.findByRole("table", { name: "Print jobs" });
    expect(within(list).getByText("Unnamed print job")).toBeTruthy();
  });

  it("says when none were put in", async () => {
    serve({ "GET /collections/7": collection() });
    render(CollectionPage);

    expect(await screen.findByText("No print jobs put in directly.")).toBeTruthy();
    expect(screen.queryByRole("table", { name: "Print jobs" })).toBeNull();
  });

  it("counts them when asking before deleting", async () => {
    serve({
      "GET /collections/7": collection({
        print_jobs: [collected(3, "Bracket v2"), collected(2, "Bracket v1")],
      }),
    });
    render(CollectionPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Delete" }));

    expect(
      screen.getByText("Delete Sensor holders? Its 2 print jobs are kept, just taken out of it."),
    ).toBeVisible();
  });

  it("names one print job in the singular", async () => {
    serve({ "GET /collections/7": collection({ print_jobs: [collected(3, "Bracket v2")] }) });
    render(CollectionPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Delete" }));

    expect(
      screen.getByText("Delete Sensor holders? Its 1 print job is kept, just taken out of it."),
    ).toBeVisible();
  });
});

describe("Put in collection on the Printer page", () => {
  it("is offered on an ended job linked to no request, in no collection", async () => {
    serve();
    render(PrinterPage);

    await screen.findByText("Calibration cube");
    expect(
      within(jobRow("Calibration cube")).getByRole("button", { name: "Put in collection" }),
    ).toBeTruthy();
    expect(
      within(jobRow("Clip plate")).queryByRole("button", { name: "Put in collection" }),
    ).toBeNull();
    expect(
      within(jobRow("Still printing")).queryByRole("button", { name: "Put in collection" }),
    ).toBeNull();
  });

  it("puts the job in the chosen collection", async () => {
    const fetch = serve({ "PUT /collections/8/print-jobs/2": collection({ id: 8 }) });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    await user.click(row.getByRole("button", { name: "Put in collection" }));
    await user.selectOptions(await row.findByRole("combobox", { name: "Collection" }), "Gifts");
    await user.click(row.getByRole("button", { name: "Save" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/collections/8/print-jobs/2",
      body: undefined,
    });
    expect(row.queryByRole("combobox", { name: "Collection" })).toBeNull();
  });

  it("puts it nowhere until a collection is chosen", async () => {
    const fetch = serve();
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    await user.click(row.getByRole("button", { name: "Put in collection" }));
    const choose = await row.findByRole("combobox", { name: "Collection" });
    expect(row.getByRole("button", { name: "Save" })).toBeDisabled();
    await fireEvent.submit(choose.closest("form") as HTMLFormElement);

    expect(fetch.calls.some((call) => call.method === "PUT")).toBe(false);
    expect(row.getByRole("combobox", { name: "Collection" })).toBeTruthy();
  });

  it("says a job in a collection with no owner is Unassigned", async () => {
    serve({
      "GET /print-jobs": [
        job(5, "Gift tag", { collection: { id: 8, name: "Gifts", owner: null } }),
      ],
    });
    render(PrinterPage);

    await screen.findByText("Gift tag");
    expect(within(jobRow("Gift tag")).getByText("No owner: Unassigned")).toBeTruthy();
  });

  it("names a job's collection and its owner in place of a person", async () => {
    serve();
    render(PrinterPage);

    await screen.findByText("Bracket v2");
    const row = within(jobRow("Bracket v2"));
    expect(row.getByRole("link", { name: "Sensor holders" }).getAttribute("href")).toBe(
      "/collections/7",
    );
    expect(row.getByText(/sam/)).toBeTruthy();
    expect(row.queryByText("Unassigned")).toBeNull();
    expect(row.queryByRole("button", { name: /person/ })).toBeNull();
  });

  it("moves a job to another collection", async () => {
    const fetch = serve({ "PUT /collections/8/print-jobs/3": collection({ id: 8 }) });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Bracket v2");
    const row = within(jobRow("Bracket v2"));
    await user.click(row.getByRole("button", { name: "Move to another collection" }));
    await user.selectOptions(await row.findByRole("combobox", { name: "Collection" }), "Gifts");
    await user.click(row.getByRole("button", { name: "Save" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/collections/8/print-jobs/3",
      body: undefined,
    });
  });

  it("takes a job out of its collection", async () => {
    const fetch = serve({ "DELETE /collections/7/print-jobs/3": collection() });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Bracket v2");
    await user.click(
      within(jobRow("Bracket v2")).getByRole("button", { name: "Take out of collection" }),
    );

    expect(fetch.calls).toContainEqual({
      method: "DELETE",
      path: "/collections/7/print-jobs/3",
      body: undefined,
    });
  });

  it("says why putting it in was refused", async () => {
    serve({
      "PUT /collections/8/print-jobs/2": new Response(
        JSON.stringify({ detail: "This print job belongs to a request." }),
        { status: 409 },
      ),
    });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    await user.click(row.getByRole("button", { name: "Put in collection" }));
    await user.selectOptions(await row.findByRole("combobox", { name: "Collection" }), "Gifts");
    await user.click(row.getByRole("button", { name: "Save" }));

    expect(await screen.findByText("This print job belongs to a request.")).toBeTruthy();
  });

  it("works on a phone too", async () => {
    viewport().phone = true;
    const fetch = serve({ "PUT /collections/7/print-jobs/2": collection() });
    render(PrinterPage);
    const user = userEvent.setup();

    await screen.findByText("Calibration cube");
    const row = within(jobRow("Calibration cube"));
    await user.click(row.getByRole("button", { name: "Put in collection" }));
    await user.selectOptions(
      await row.findByRole("combobox", { name: "Collection" }),
      "Sensor holders (sam)",
    );
    await user.click(row.getByRole("button", { name: "Save" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/collections/7/print-jobs/2",
      body: undefined,
    });
  });
});
