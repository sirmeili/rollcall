import { render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PrintRequest, RequestJob } from "#lib/api/requests.ts";
import type { FilamentCost } from "#lib/api/stats.ts";
import { setTimeZone } from "#lib/format.ts";
import { STATS_NOTE } from "#lib/stats.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me } from "../test/fixtures.ts";
import { request } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "41" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const api = vi.hoisted(() => ({ getRequest: vi.fn() }));
vi.mock("#lib/api/requests.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/requests.ts")>()),
  getRequest: api.getRequest,
}));

const { session } = await import("#lib/auth/session.svelte.ts");
const DetailPage = (await import("./requests/[id]/+page.svelte")).default;

const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });

function cost(known: number, unpriced = 0, provisional = false): FilamentCost {
  return { known_minor: known, unpriced_grams: unpriced, provisional };
}

function job(id: number, filament_cost: FilamentCost | null): RequestJob {
  return {
    id,
    name: `Cable clip ${id}`,
    printer_name: "P1S",
    started_at: "2026-11-18T09:20:00Z",
    ended_at: filament_cost ? "2026-11-18T10:58:00Z" : null,
    result: filament_cost ? "finished" : null,
    result_corrected: false,
    usage: null,
    filament_cost,
  };
}

/** Reprinted once: a failed job in attempt 1, a finished one and a running one in 2. */
function reprinted(fields: Partial<PrintRequest> = {}): PrintRequest {
  return request({
    status: "printing",
    attempt: 2,
    print_jobs: [
      { attempt: 2, jobs: [job(3, null), job(2, cost(220, 0, true))] },
      { attempt: 1, jobs: [job(1, cost(80))] },
    ],
    filament_cost: cost(300, 0, true),
    ...fields,
  });
}

async function section(): Promise<HTMLElement> {
  const heading = await screen.findByRole("heading", { name: "Print jobs" });
  return heading.closest("section")!;
}

function jobItem(name: string): HTMLElement {
  return screen.getByText(name).closest("li")!;
}

beforeEach(() => {
  setTimeZone("UTC");
  viewport().phone = false;
  session.user = SAM;
});
afterEach(() => {
  vi.resetAllMocks();
});

describe("Filament cost on a request and its print jobs", () => {
  it("shows the request's cost over every attempt, and each ended job's own", async () => {
    api.getRequest.mockResolvedValue(reprinted());
    render(DetailPage);

    const jobs = await section();
    expect(within(jobs).getAllByText(/^about \$3\.00$/)).toHaveLength(1);
    expect(within(jobItem("Cable clip 2")).getByText("about $2.20")).toBeTruthy();
    expect(within(jobItem("Cable clip 1")).getByText("$0.80")).toBeTruthy();
    // A running job has no cost yet.
    expect(within(jobItem("Cable clip 3")).queryByText("Filament cost")).toBeNull();
  });

  it("shows the known cost plus the grams with no price", async () => {
    api.getRequest.mockResolvedValue(
      reprinted({
        print_jobs: [{ attempt: 1, jobs: [job(1, cost(1420, 85))] }],
        attempt: 1,
        filament_cost: cost(1420, 85),
      }),
    );
    render(DetailPage);

    await section();
    expect(screen.getAllByText("$14.20 + 85 g with no price")).toHaveLength(2);
  });

  it("opens the Stats page's note from each cost's info hint", async () => {
    api.getRequest.mockResolvedValue(reprinted());
    render(DetailPage);
    const user = userEvent.setup();

    const jobs = await section();
    const hints = within(jobs).getAllByRole("button", { name: "About this cost" });
    // The request's and the two ended jobs'.
    expect(hints).toHaveLength(3);
    expect(screen.queryByRole("note")).toBeNull();

    await user.click(hints[0]);

    expect(hints[0].getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByRole("note").textContent).toBe(STATS_NOTE);
    await user.click(hints[0]);
    expect(screen.queryByRole("note")).toBeNull();
  });

  it("is left out until a print job has ended", async () => {
    api.getRequest.mockResolvedValue(
      reprinted({
        attempt: 1,
        print_jobs: [{ attempt: 1, jobs: [job(3, null)] }],
        filament_cost: null,
      }),
    );
    render(DetailPage);

    const jobs = await section();
    expect(within(jobs).queryByText("Filament cost")).toBeNull();
  });
});
