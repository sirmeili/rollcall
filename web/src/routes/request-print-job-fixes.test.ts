import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "#lib/api/client.ts";
import type { PrintJobOut } from "#lib/api/print-jobs.ts";
import type { PrintRequest, RequestJob } from "#lib/api/requests.ts";
import type { Me } from "#lib/api/types.ts";
import { setTimeZone } from "#lib/format.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me } from "../test/fixtures.ts";
import { request } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "41" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const api = vi.hoisted(() => ({
  getRequest: vi.fn(),
  setJobCount: vi.fn(),
  linkPrintJob: vi.fn(),
  unlinkPrintJob: vi.fn(),
  correctPrintJob: vi.fn(),
  listPrintJobs: vi.fn(),
}));
vi.mock("#lib/api/requests.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/requests.ts")>()),
  getRequest: api.getRequest,
  setJobCount: api.setJobCount,
  linkPrintJob: api.linkPrintJob,
  unlinkPrintJob: api.unlinkPrintJob,
}));
vi.mock("#lib/api/print-jobs.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/print-jobs.ts")>()),
  correctPrintJob: api.correctPrintJob,
  listPrintJobs: api.listPrintJobs,
}));

const { session } = await import("#lib/auth/session.svelte.ts");
const DetailPage = (await import("./requests/[id]/+page.svelte")).default;

const DANA = me("editor", { id: 3, username: "dana" });
const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });

function signIn(user: Me): void {
  session.user = user;
}

function job(id: number, result: RequestJob["result"]): RequestJob {
  return {
    id,
    name: `Plate ${id}`,
    printer_name: "P1S",
    started_at: "2026-11-18T09:20:00Z",
    ended_at: result ? "2026-11-18T10:58:00Z" : null,
    result,
    result_corrected: false,
    usage: [],
    filament_cost: null,
  };
}

/** Queued between jobs: 2 of 6 printed, 1 failed, 1 whose end wasn't seen. */
function between(fields: Partial<PrintRequest> = {}): PrintRequest {
  return request({
    status: "queued",
    job_count: 6,
    progress: { finished: 2, failed: 1, job_count: 6 },
    print_jobs: [
      {
        attempt: 1,
        jobs: [job(4, "end_not_seen"), job(3, "failed"), job(2, "finished"), job(1, "finished")],
      },
    ],
    can_mark_next_to_print: true,
    can_change_job_count: true,
    can_link_print_job: true,
    can_fix_print_jobs: true,
    ...fields,
  });
}

function stray(id: number, fields: Partial<PrintJobOut> = {}): PrintJobOut {
  return {
    id,
    printer_id: 1,
    printer_name: "X1C",
    name: `Stray ${id}`,
    started_at: "2026-11-18T12:00:00Z",
    ended_at: "2026-11-18T13:00:00Z",
    result: "finished",
    result_corrected: false,
    slots: [],
    request: null,
    person: null,
    collection: null,
    ...fields,
  };
}

function jobRow(name: string): HTMLElement {
  return screen.getByText(name).closest("li") as HTMLElement;
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2026-11-18T15:00:00Z") });
  setTimeZone("UTC");
  viewport().phone = false;
});
afterEach(() => {
  vi.useRealTimers();
  vi.resetAllMocks();
});

describe("Lowering the job count", () => {
  it("to the jobs printed asks first, then moves the request to Done", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.setJobCount.mockResolvedValue(between({ status: "done", job_count: 2 }));
    render(DetailPage);
    const user = userEvent.setup();

    const count = await screen.findByLabelText("Job count");
    await user.clear(count);
    await user.type(count, "2");
    await user.click(screen.getByRole("button", { name: "Change" }));

    const ask = screen.getByRole("alertdialog", { name: "Finish this request?" });
    expect(ask.textContent).toContain("2 already printed");
    expect(ask.textContent).toContain("moves it to Done");
    expect(api.setJobCount).not.toHaveBeenCalled();
    await user.click(within(ask).getByRole("button", { name: "Move to Done" }));

    expect(api.setJobCount).toHaveBeenCalledWith(41, "queued", 2);
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("is not changed when the confirm is cancelled", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    render(DetailPage);
    const user = userEvent.setup();

    const count = await screen.findByLabelText("Job count");
    await user.clear(count);
    await user.type(count, "1");
    await user.click(screen.getByRole("button", { name: "Change" }));
    const ask = screen.getByRole("alertdialog", { name: "Finish this request?" });
    await user.click(within(ask).getByRole("button", { name: "Cancel" }));

    expect(api.setJobCount).not.toHaveBeenCalled();
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("above the jobs printed changes it without asking", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.setJobCount.mockResolvedValue(between({ job_count: 3 }));
    render(DetailPage);
    const user = userEvent.setup();

    const count = await screen.findByLabelText("Job count");
    await user.clear(count);
    await user.type(count, "3");
    await user.click(screen.getByRole("button", { name: "Change" }));

    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(api.setJobCount).toHaveBeenCalledWith(41, "queued", 3);
  });
});

describe("Fixing the request's print jobs", () => {
  it("unlinks a job, showing the request as it is now", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.unlinkPrintJob.mockResolvedValue(
      between({ progress: { finished: 1, failed: 1, job_count: 6 } }),
    );
    render(DetailPage);
    const user = userEvent.setup();

    await screen.findByText("Plate 2");
    await user.click(within(jobRow("Plate 2")).getByRole("button", { name: "Unlink" }));

    expect(api.unlinkPrintJob).toHaveBeenCalledWith(41, "queued", 2);
    expect((await screen.findByText("1 of 6 printed")).textContent).toContain("1 failed");
  });

  it("corrects a finished job to failed, a failed one to finished, and settles an unseen end", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.correctPrintJob.mockResolvedValue(undefined);
    render(DetailPage);
    const user = userEvent.setup();

    await screen.findByText("Plate 2");
    expect(within(jobRow("Plate 2")).queryByRole("button", { name: "Mark finished" })).toBeNull();
    expect(within(jobRow("Plate 3")).queryByRole("button", { name: "Mark failed" })).toBeNull();
    await user.click(within(jobRow("Plate 2")).getByRole("button", { name: "Mark failed" }));
    await user.click(within(jobRow("Plate 3")).getByRole("button", { name: "Mark finished" }));
    const unseen = within(jobRow("Plate 4"));
    expect(unseen.getByRole("button", { name: "Mark failed" })).toBeTruthy();
    await user.click(unseen.getByRole("button", { name: "Mark finished" }));

    expect(api.correctPrintJob.mock.calls).toEqual([
      [2, "failed"],
      [3, "finished"],
      [4, "finished"],
    ]);
    // Each correction reads the request again, recounted.
    expect(api.getRequest).toHaveBeenCalledTimes(4);
  });

  it("marks a corrected result", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(
      between({
        can_fix_print_jobs: false,
        print_jobs: [{ attempt: 1, jobs: [{ ...job(1, "failed"), result_corrected: true }] }],
      }),
    );
    render(DetailPage);

    await screen.findByText("Plate 1");
    expect(within(jobRow("Plate 1")).getByText("Corrected")).toBeTruthy();
  });

  it("offers nothing on a request that can't be fixed, or on an earlier attempt's jobs", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(
      between({
        attempt: 2,
        print_jobs: [
          { attempt: 2, jobs: [job(5, "finished")] },
          { attempt: 1, jobs: [job(1, "finished")] },
        ],
      }),
    );
    render(DetailPage);

    await screen.findByText("Plate 1");
    expect(within(jobRow("Plate 5")).getByRole("button", { name: "Unlink" })).toBeTruthy();
    expect(within(jobRow("Plate 1")).queryByRole("button")).toBeNull();
  });

  it("is not offered to the requester", async () => {
    signIn(SAM);
    api.getRequest.mockResolvedValue(
      between({ can_fix_print_jobs: false, can_link_print_job: false }),
    );
    render(DetailPage);

    await screen.findByText("Plate 2");
    expect(within(jobRow("Plate 2")).queryByRole("button")).toBeNull();
    expect(screen.queryByRole("button", { name: "Link a print job" })).toBeNull();
  });

  it("says why a fix was refused", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.unlinkPrintJob.mockRejectedValue(
      new ApiError(409, "This request has changed. Reload to see it."),
    );
    render(DetailPage);
    const user = userEvent.setup();

    await screen.findByText("Plate 2");
    await user.click(within(jobRow("Plate 2")).getByRole("button", { name: "Unlink" }));

    const section = screen.getByRole("heading", { name: "Print jobs" }).closest("section")!;
    expect(await within(section).findByRole("alert")).toHaveTextContent(
      "This request has changed. Reload to see it.",
    );
  });

  it("links a print job that belongs to no request", async () => {
    signIn(DANA);
    api.getRequest.mockResolvedValue(between());
    api.listPrintJobs.mockResolvedValue([
      stray(9),
      stray(8, { request: { id: 39, title: "Hinge plate", status: "queued", progress: null } }),
      stray(7, { result: "failed" }),
    ]);
    api.linkPrintJob.mockResolvedValue(
      between({ progress: { finished: 3, failed: 1, job_count: 6 } }),
    );
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Link a print job" }));
    const dialog = await screen.findByRole("dialog", { name: "Link a print job" });
    // Only the jobs that belong to no request.
    expect(within(dialog).getAllByRole("radio")).toHaveLength(2);
    expect(within(dialog).queryByText(/Stray 8/)).toBeNull();
    await user.click(within(dialog).getByLabelText(/Stray 7/));
    await user.click(within(dialog).getByRole("button", { name: "Link" }));

    expect(api.linkPrintJob).toHaveBeenCalledWith(41, "queued", 7);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(await screen.findByText("3 of 6 printed")).toBeTruthy();
  });
});
