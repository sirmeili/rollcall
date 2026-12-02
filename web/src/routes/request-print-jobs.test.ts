import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "#lib/api/client.ts";
import type { PrinterNow } from "#lib/api/print-jobs.ts";
import type { PrintRequest, RequestJob } from "#lib/api/requests.ts";
import type { Me } from "#lib/api/types.ts";
import { setTimeZone } from "#lib/format.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me } from "../test/fixtures.ts";
import { request, row } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "41" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const api = vi.hoisted(() => ({
  getRequest: vi.fn(),
  markNextToPrint: vi.fn(),
  setJobCount: vi.fn(),
  listCurrentJobs: vi.fn(),
}));
vi.mock("#lib/api/requests.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/requests.ts")>()),
  getRequest: api.getRequest,
  markNextToPrint: api.markNextToPrint,
  setJobCount: api.setJobCount,
}));
vi.mock("#lib/api/print-jobs.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/print-jobs.ts")>()),
  listCurrentJobs: api.listCurrentJobs,
}));

const { session } = await import("#lib/auth/session.svelte.ts");
const DetailPage = (await import("./requests/[id]/+page.svelte")).default;
const RequestCards = (await import("#lib/components/requests/RequestCards.svelte")).default;
const RequestTable = (await import("#lib/components/requests/RequestTable.svelte")).default;

const DANA = me("editor", { id: 3, username: "dana" });
const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });

function signIn(user: Me): void {
  session.user = user;
}

function job(id: number, result: RequestJob["result"], printer = "P1S"): RequestJob {
  return {
    id,
    name: "Cable clip x4",
    printer_name: printer,
    started_at: "2026-11-18T09:20:00Z",
    ended_at: result ? "2026-11-18T10:58:00Z" : null,
    result,
    result_corrected: false,
    usage: [],
    filament_cost: null,
  };
}

/** Queued between jobs: 1 of 6 printed, 1 failed, marked on the P1S. */
function between(fields: Partial<PrintRequest> = {}): PrintRequest {
  return request({
    status: "queued",
    job_count: 6,
    progress: { finished: 1, failed: 1, job_count: 6 },
    print_jobs: [{ attempt: 1, jobs: [job(2, "failed"), job(1, "finished")] }],
    next_to_print: [{ printer_id: 1, printer_name: "P1S" }],
    can_mark_next_to_print: true,
    can_change_job_count: true,
    ...fields,
  });
}

function printerNow(id: number, name: string, fields: Partial<PrinterNow> = {}): PrinterNow {
  return {
    id,
    name,
    online: true,
    last_report_at: null,
    current_job: null,
    next_to_print: null,
    ...fields,
  };
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-18T15:00:00Z") });
  setTimeZone("UTC");
  viewport().phone = false;
  nav.page.params = { id: "41" };
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

describe("The progress badge", () => {
  it("shows k of N printed, and how many failed, on the request", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(between({ next_to_print: [] }));
    render(DetailPage);

    const badge = await screen.findByText("1 of 6 printed");
    expect(badge.textContent).toBe("1 of 6 printed · 1 failed");
  });

  it("is left out while the attempt has no print job", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(request({ status: "queued" }));
    render(DetailPage);

    await screen.findByRole("heading", { name: "Print jobs" });
    expect(screen.queryByText(/printed/)).toBeNull();
  });

  it("shows on the request cards and table, without failed when none did", () => {
    const rows = [row({ status: "printing", progress: { finished: 2, failed: 0, job_count: 6 } })];
    render(RequestCards, { requests: rows, showRequester: false });
    render(RequestTable, { requests: rows, showRequester: false });

    const badges = screen.getAllByText("2 of 6 printed");
    expect(badges).toHaveLength(2);
    expect(badges[0].textContent).toBe("2 of 6 printed");
  });
});

describe("The Print jobs section", () => {
  it("lists the attempt's jobs, newest first, with their result and printer", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(between({ next_to_print: [] }));
    render(DetailPage);

    const list = await screen.findByRole("list", { name: "Attempt 1 print jobs" });
    const items = within(list).getAllByRole("listitem");
    expect(items.map((item) => within(item).getByText(/Failed|Finished/).textContent)).toEqual([
      "Failed",
      "Finished",
    ]);
    expect(items[0].textContent).toContain("P1S");
    // One attempt: not titled.
    expect(screen.queryByText("Attempt 1")).toBeNull();
  });

  it("titles each attempt once the request has been reprinted", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(
      request({
        status: "queued",
        attempt: 2,
        print_jobs: [
          { attempt: 2, jobs: [] },
          { attempt: 1, jobs: [job(4, "end_not_seen"), job(3, null)] },
        ],
      }),
    );
    render(DetailPage);

    const heading = await screen.findByRole("heading", { name: "Print jobs" });
    const section = heading.closest("section")!;
    expect(within(section).getByText("Attempt 2")).toBeTruthy();
    expect(within(section).getByText("No print jobs yet.")).toBeTruthy();
    const older = screen.getByRole("list", { name: "Attempt 1 print jobs" });
    expect(within(older).getByText("End not seen")).toBeTruthy();
    expect(within(older).getByText("Printing")).toBeTruthy();
  });

  it("is left out of a request that hasn't reached the queue", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(request({ status: "submitted" }));
    render(DetailPage);

    await screen.findByRole("heading", { name: "The model" });
    expect(screen.queryByRole("heading", { name: "Print jobs" })).toBeNull();
  });
});

describe("Next to print", () => {
  it("shows an Editor the printers it is marked on and its job count", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    render(DetailPage);

    const card = (await screen.findByRole("heading", { name: "Printing" })).closest("section")!;
    expect(within(card).getByText("P1S")).toBeTruthy();
    expect(within(card).getByLabelText("Job count")).toHaveValue(6);
    // Lowering it to the 1 already printed, or below, finishes the request (#355).
    expect(within(card).getByText(/1 or fewer\s+finishes it/)).toBeTruthy();
  });

  it("is not shown to the requester", async () => {
    signIn(SAM);
    // As the server answers a requester: no marks, and nothing they may change.
    api.getRequest.mockResolvedValue(
      between({ next_to_print: [], can_mark_next_to_print: false, can_change_job_count: false }),
    );
    render(DetailPage);

    await screen.findByRole("heading", { name: "Print jobs" });
    expect(screen.queryByRole("heading", { name: "Printing" })).toBeNull();
  });

  it("marks it on the printer chosen, saying whose mark it replaces", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.listCurrentJobs.mockResolvedValue([
      printerNow(1, "P1S", {
        next_to_print: { id: 41, title: "Wingspan insert", status: "queued", progress: null },
      }),
      printerNow(2, "X1C", {
        next_to_print: { id: 39, title: "Hinge plate", status: "queued", progress: null },
      }),
      printerNow(3, "A1"),
    ]);
    api.markNextToPrint.mockResolvedValue(
      between({
        next_to_print: [
          { printer_id: 1, printer_name: "P1S" },
          { printer_id: 2, printer_name: "X1C" },
        ],
      }),
    );
    render(DetailPage);

    await userEvent.click(await screen.findByRole("button", { name: "Next to print on …" }));
    const dialog = await screen.findByRole("dialog", { name: "Next to print on …" });
    expect(within(dialog).getByText("Already next to print here")).toBeTruthy();
    expect(within(dialog).getByText("Replaces #39 Hinge plate")).toBeTruthy();
    expect(within(dialog).getByText("Nothing marked")).toBeTruthy();
    await userEvent.click(within(dialog).getByRole("radio", { name: /X1C/ }));
    await userEvent.clear(within(dialog).getByLabelText("Job count"));
    await userEvent.type(within(dialog).getByLabelText("Job count"), "4");
    await userEvent.click(within(dialog).getByRole("button", { name: "Mark next to print" }));

    expect(api.markNextToPrint).toHaveBeenCalledWith(41, "queued", 2, 4);
    expect(screen.queryByRole("dialog")).toBeNull();
    const card = screen.getByRole("heading", { name: "Printing" }).closest("section")!;
    expect(within(card).getByText("X1C")).toBeTruthy();
  });

  it("says why a mark was refused, and keeps the dialog open", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.listCurrentJobs.mockResolvedValue([printerNow(1, "P1S")]);
    api.markNextToPrint.mockRejectedValue(
      new ApiError(422, "invalid", {
        problems: { job_count: "Give more than the 1 already printed." },
      }),
    );
    render(DetailPage);

    await userEvent.click(await screen.findByRole("button", { name: "Next to print on …" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.click(within(dialog).getByRole("button", { name: "Mark next to print" }));

    expect(await within(dialog).findByRole("alert")).toHaveTextContent(
      "Give more than the 1 already printed.",
    );
  });

  it("is not offered where the server doesn't allow it", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(
      between({ status: "printing", can_mark_next_to_print: false }),
    );
    render(DetailPage);

    await screen.findByRole("heading", { name: "Printing" });
    expect(screen.queryByRole("button", { name: "Next to print on …" })).toBeNull();
  });

  it("changes the job count", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.setJobCount.mockResolvedValue(
      between({ job_count: 8, progress: { finished: 1, failed: 1, job_count: 8 } }),
    );
    render(DetailPage);

    const count = await screen.findByLabelText("Job count");
    await userEvent.clear(count);
    await userEvent.type(count, "8");
    await userEvent.click(screen.getByRole("button", { name: "Change" }));

    expect(api.setJobCount).toHaveBeenCalledWith(41, "queued", 8);
    expect(await screen.findByText("1 of 8 printed")).toBeTruthy();
  });
});
