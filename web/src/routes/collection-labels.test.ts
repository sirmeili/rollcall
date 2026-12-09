import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Collection, CollectionRow } from "#lib/api/collections.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { flush, later, NO_TOTALS, serverTrouble } from "../test/collection-fixtures.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "7" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const ListPage = (await import("./collections/+page.svelte")).default;
const DetailPage = (await import("./collections/[id]/+page.svelte")).default;

function row(overrides: Partial<CollectionRow> = {}): CollectionRow {
  return {
    id: 7,
    name: "Sensor holders",
    owner: { id: 2, username: "sam" },
    last_activity: "2026-12-07T10:00:00Z",
    labels: [],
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
    can_change_owner: false,
    requests: [],
    print_jobs: [],
    totals: NO_TOTALS,
    labels: [],
    ...overrides,
  };
}

function serve(routes: Record<string, unknown> = {}) {
  const fetch = fakeFetch(routes);
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

function labelsShown(): string[] {
  const list = screen.getByRole("list", { name: "Labels" });
  return within(list)
    .getAllByRole("listitem")
    .map((item) => item.firstChild?.textContent?.trim() ?? "");
}

/** The labels the type-ahead offers. */
function offered(): string[] {
  return [...document.querySelectorAll("#collection-labels option")].map(
    (option) => (option as HTMLOptionElement).value,
  );
}

beforeEach(() => {
  session.user = me("viewer", { id: 2, username: "sam", requester: true });
  session.loaded = true;
});
afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("Labels on the Collections page", () => {
  it("shows each collection's labels", async () => {
    serve({
      "GET /collections": [row({ labels: ["Gifts", "Winnie"] }), row({ id: 8, name: "Plain" })],
    });
    render(ListPage);

    const list = await screen.findByRole("list", { name: "Collections" });
    const first = within(list).getByRole("link", { name: "Sensor holders" }).closest("li");
    expect(first).not.toBeNull();
    const labels = within(first as HTMLElement).getByRole("list", { name: "Labels" });
    expect(
      within(labels)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual(["Gifts", "Winnie"]);
    const plain = within(list).getByRole("link", { name: "Plain" }).closest("li");
    expect(within(plain as HTMLElement).queryByRole("list", { name: "Labels" })).toBeNull();
  });
});

describe("Labels on the Collection page", () => {
  it("shows its labels", async () => {
    serve({ "GET /collections/7": collection({ labels: ["Gifts", "Winnie"] }) });
    render(DetailPage);

    await screen.findByRole("heading", { name: "Sensor holders" });
    expect(labelsShown()).toEqual(["Gifts", "Winnie"]);
  });

  it("puts a label on, offering labels already used as you type", async () => {
    const fetch = serve({
      "GET /collections/7": collection({ labels: ["Gifts"] }),
      "GET /collections/labels?prefix=W": ["Winnie", "Wine rack"],
      "GET /collections/labels?prefix=Wi": ["Winnie", "Wine rack"],
      "PUT /collections/7/labels": collection({ labels: ["Gifts", "Winnie"] }),
    });
    render(DetailPage);
    const user = userEvent.setup();

    const input = await screen.findByRole("combobox", { name: "Add a label" });
    await user.type(input, "Wi");
    await waitFor(() => {
      const options = [...document.querySelectorAll("datalist option")].map(
        (option) => (option as HTMLOptionElement).value,
      );
      expect(options).toEqual(["Winnie", "Wine rack"]);
    });
    await user.clear(input);
    await user.type(input, "Winnie");
    await user.click(screen.getByRole("button", { name: "Add label" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/collections/7/labels",
      body: { labels: ["Gifts", "Winnie"] },
    });
    await waitFor(() => expect(labelsShown()).toEqual(["Gifts", "Winnie"]));
    expect(input).toHaveValue("");
  });

  it("offers nothing when the look-up fails, and still puts the label on", async () => {
    const fetch = serve({
      "GET /collections/7": collection(),
      "GET /collections/labels?prefix=W": ["Winnie"],
      "GET /collections/labels?prefix=Wo": new Response(JSON.stringify({ detail: "Busy" }), {
        status: 500,
      }),
      "PUT /collections/7/labels": collection({ labels: ["Wo"] }),
    });
    render(DetailPage);
    const user = userEvent.setup();

    const input = await screen.findByRole("combobox", { name: "Add a label" });
    await user.type(input, "W");
    await waitFor(() => expect(document.querySelectorAll("datalist option")).toHaveLength(1));
    await user.type(input, "o");
    await waitFor(() => expect(document.querySelectorAll("datalist option")).toHaveLength(0));
    await user.click(screen.getByRole("button", { name: "Add label" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/collections/7/labels",
      body: { labels: ["Wo"] },
    });
  });

  it("keeps the latest look-up's labels when earlier ones answer late", async () => {
    const first = later();
    const second = later();
    serve({
      "GET /collections/7": collection(),
      "GET /collections/labels?prefix=W": first.answer,
      "GET /collections/labels?prefix=Wi": second.answer,
      "GET /collections/labels?prefix=Win": ["Winnie"],
    });
    render(DetailPage);

    await userEvent
      .setup()
      .type(await screen.findByRole("combobox", { name: "Add a label" }), "Win");
    await waitFor(() => expect(offered()).toEqual(["Winnie"]));
    first.settle(["Wardrobe"]);
    second.settle(serverTrouble());
    await flush();

    expect(offered()).toEqual(["Winnie"]);
  });

  it("puts nothing on when only spaces are submitted", async () => {
    const fetch = serve({ "GET /collections/7": collection({ labels: ["Gifts"] }) });
    render(DetailPage);
    const input = await screen.findByRole("combobox", { name: "Add a label" });
    await userEvent.setup().type(input, "   ");

    await fireEvent.submit(input.closest("form") as HTMLFormElement);

    expect(fetch.calls.some((call) => call.method === "PUT")).toBe(false);
    expect(labelsShown()).toEqual(["Gifts"]);
  });

  it("takes a label off", async () => {
    const fetch = serve({
      "GET /collections/7": collection({ labels: ["Gifts", "Winnie"] }),
      "PUT /collections/7/labels": collection({ labels: ["Winnie"] }),
    });
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Take off Gifts" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/collections/7/labels",
      body: { labels: ["Winnie"] },
    });
    await waitFor(() => expect(labelsShown()).toEqual(["Winnie"]));
  });

  it("says why a label was refused, keeping what was typed", async () => {
    serve({
      "GET /collections/7": collection(),
      "PUT /collections/7/labels": new Response(
        JSON.stringify({ detail: { problems: { labels: "A label can't have a comma in it." } } }),
        { status: 422 },
      ),
    });
    render(DetailPage);
    const user = userEvent.setup();

    const input = await screen.findByRole("combobox", { name: "Add a label" });
    await user.type(input, "Winnie, Gifts");
    await user.click(screen.getByRole("button", { name: "Add label" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("A label can't have a comma in it.");
    expect(input).toHaveValue("Winnie, Gifts");
  });

  it("offers no labelling to someone who may not edit it", async () => {
    serve({ "GET /collections/7": collection({ can_edit: false, labels: ["Gifts"] }) });
    render(DetailPage);

    await screen.findByRole("heading", { name: "Sensor holders" });
    expect(labelsShown()).toEqual(["Gifts"]);
    expect(screen.queryByRole("combobox", { name: "Add a label" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Take off Gifts" })).toBeNull();
  });
});
