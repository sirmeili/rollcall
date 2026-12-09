import { fireEvent, render, screen, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Collection, CollectionRow } from "#lib/api/collections.ts";
import type { Me } from "#lib/api/types.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { visibleNav } from "#lib/nav.ts";
import { NO_TOTALS } from "../test/collection-fixtures.ts";
import { fakeFetch, me } from "../test/fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "7" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const ListPage = (await import("./collections/+page.svelte")).default;
const DetailPage = (await import("./collections/[id]/+page.svelte")).default;

const SAM = me("viewer", { id: 2, username: "sam", requester: true });
const DANA = me("editor", { id: 3, username: "dana" });
const VIC = me("viewer", { id: 4, username: "vic" });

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
    description: "v2 has a wider clip",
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

function signIn(user: Me): void {
  session.user = user;
  session.loaded = true;
}

function serve(routes: Record<string, unknown> = {}) {
  const fetch = fakeFetch(routes);
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

function problems(found: Record<string, string>): Response {
  return new Response(JSON.stringify({ detail: { problems: found } }), { status: 422 });
}

beforeEach(() => {
  signIn(SAM);
  nav.page.params = { id: "7" };
});
afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("The Collections link", () => {
  it("is for Requesters, Editors and Admins, after Requests", () => {
    for (const user of [SAM, DANA, me("admin")]) {
      const labels = visibleNav(user).map((item) => item.label);
      expect(labels[labels.indexOf("Requests") + 1]).toBe("Collections");
    }
  });

  it("is not for a Viewer without Requester", () => {
    expect(visibleNav(VIC).map((item) => item.label)).not.toContain("Collections");
  });
});

describe("Collections page", () => {
  it("lists a Requester's own collections, newest activity first, without owners", async () => {
    serve({
      "GET /collections": [row(), row({ id: 8, name: "Gifts" })],
    });
    render(ListPage);

    const list = await screen.findByRole("list", { name: "Collections" });
    const links = within(list).getAllByRole("link");
    expect(links.map((link) => link.textContent)).toEqual(["Sensor holders", "Gifts"]);
    expect(links[0]).toHaveAttribute("href", "/collections/7");
    expect(screen.getByText("Your collections. Most recently active first.")).toBeVisible();
    expect(within(list).queryByText("sam")).toBeNull();
  });

  it("shows Editors and Admins every collection with its owner, or No owner", async () => {
    signIn(DANA);
    serve({
      "GET /collections?owner=me": [],
      "GET /collections?owner=everyone": [row(), row({ id: 8, name: "Old", owner: null })],
    });
    render(ListPage);
    await screen.findByText("No collections yet");

    await userEvent
      .setup()
      .selectOptions(screen.getByRole("combobox", { name: "Owner" }), "Everyone");

    const list = await screen.findByRole("list", { name: "Collections" });
    expect(
      screen.getByText("Collections from everyone. Most recently active first."),
    ).toBeVisible();
    const items = within(list).getAllByRole("listitem");
    expect(within(items[0]).getByText("sam")).toBeVisible();
    expect(within(items[1]).getByText("No owner")).toBeVisible();
  });

  it("says why the list didn't load", async () => {
    serve({
      "GET /collections": new Response(JSON.stringify({ detail: "Server trouble" }), {
        status: 500,
      }),
    });
    render(ListPage);

    expect(await screen.findByRole("alert")).toHaveTextContent("Server trouble.");
  });

  it("says so when there are none", async () => {
    serve({ "GET /collections": [] });
    render(ListPage);

    expect(await screen.findByText("No collections yet")).toBeVisible();
  });

  it("creates a collection and opens it", async () => {
    const fetch = serve({
      "GET /collections": [],
      "POST /collections": collection({ id: 9 }),
    });
    render(ListPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "New collection" }));
    await user.type(screen.getByRole("textbox", { name: "Name" }), "Sensor holders");
    await user.type(screen.getByRole("textbox", { name: /Description/ }), "Test prints");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(fetch.calls).toContainEqual({
      method: "POST",
      path: "/collections",
      body: { name: "Sensor holders", description: "Test prints" },
    });
    expect(nav.goto).toHaveBeenCalledWith("/collections/9");
  });

  it("shows why a new collection was refused", async () => {
    serve({
      "GET /collections": [],
      "POST /collections": problems({
        name: "You already have a collection called Gifts.",
      }),
    });
    render(ListPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "New collection" }));
    await user.type(screen.getByRole("textbox", { name: "Name" }), "Gifts");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "You already have a collection called Gifts.",
    );
    expect(nav.goto).not.toHaveBeenCalled();
  });
});

describe("Collection page", () => {
  it("shows its name, owner and description", async () => {
    serve({ "GET /collections/7": collection() });
    render(DetailPage);

    expect(await screen.findByRole("heading", { name: "Sensor holders" })).toBeVisible();
    expect(screen.getByText("sam")).toBeVisible();
    expect(screen.getByText("v2 has a wider clip")).toBeVisible();
  });

  it("shows No owner for a collection whose owner's account was deleted", async () => {
    signIn(DANA);
    serve({ "GET /collections/7": collection({ owner: null, can_change_owner: true }) });
    render(DetailPage);

    expect(await screen.findByText("No owner")).toBeVisible();
  });

  it("says when it isn't there or isn't yours", async () => {
    serve({});
    render(DetailPage);

    expect(await screen.findByRole("alert")).toHaveTextContent("Not found");
  });

  it("renames it and edits its description", async () => {
    const fetch = serve({
      "GET /collections/7": collection(),
      "PATCH /collections/7": collection({ name: "Sensor holders v3", description: "" }),
    });
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Edit" }));
    const name = screen.getByRole("textbox", { name: "Name" });
    await user.clear(name);
    await user.type(name, "Sensor holders v3");
    await user.clear(screen.getByRole("textbox", { name: /Description/ }));
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(fetch.calls).toContainEqual({
      method: "PATCH",
      path: "/collections/7",
      body: { name: "Sensor holders v3", description: "" },
    });
    expect(await screen.findByRole("heading", { name: "Sensor holders v3" })).toBeVisible();
    expect(screen.queryByRole("textbox", { name: "Name" })).toBeNull();
  });

  it("offers no Edit or Delete to someone who may not", async () => {
    serve({ "GET /collections/7": collection({ can_edit: false }) });
    render(DetailPage);

    await screen.findByRole("heading", { name: "Sensor holders" });
    expect(screen.queryByRole("button", { name: "Edit" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Delete" })).toBeNull();
  });

  it("asks before deleting, then goes back to Collections", async () => {
    const fetch = serve({
      "GET /collections/7": collection(),
      "DELETE /collections/7": new Response(null, { status: 204 }),
    });
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Delete" }));
    expect(screen.getByText(/Delete Sensor holders\?/)).toBeVisible();
    expect(fetch.calls.some((call) => call.method === "DELETE")).toBe(false);
    await user.click(screen.getByRole("button", { name: "Delete collection" }));

    expect(fetch.calls).toContainEqual({
      method: "DELETE",
      path: "/collections/7",
      body: undefined,
    });
    expect(nav.goto).toHaveBeenCalledWith("/collections", { replaceState: true });
  });

  it("says why it couldn't be deleted, and stays on it", async () => {
    serve({
      "GET /collections/7": collection(),
      "DELETE /collections/7": new Response(
        JSON.stringify({ detail: "This collection was already deleted." }),
        { status: 409 },
      ),
    });
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Delete" }));
    await user.click(screen.getByRole("button", { name: "Delete collection" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "This collection was already deleted.",
    );
    expect(nav.goto).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Delete collection" })).toBeEnabled();
  });

  it("keeps it when deleting is cancelled", async () => {
    const fetch = serve({ "GET /collections/7": collection() });
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Delete" }));
    await user.click(screen.getByRole("button", { name: "Cancel" }));

    expect(screen.queryByRole("button", { name: "Delete collection" })).toBeNull();
    expect(fetch.calls.some((call) => call.method === "DELETE")).toBe(false);
  });

  it("lets Editors and Admins hand it to another owner", async () => {
    signIn(DANA);
    const fetch = serve({
      "GET /collections/7": collection({ can_change_owner: true }),
      "GET /print-jobs/people": [
        { id: 2, username: "sam" },
        { id: 5, username: "winnie" },
      ],
      "PUT /collections/7/owner": collection({
        owner: { id: 5, username: "winnie" },
        can_change_owner: true,
      }),
    });
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Change owner" }));
    await user.selectOptions(await screen.findByRole("combobox", { name: "Owner" }), "winnie");
    await user.click(screen.getByRole("button", { name: "Save owner" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/collections/7/owner",
      body: { owner_id: 5 },
    });
    expect(await screen.findByText("winnie")).toBeVisible();
  });

  it("hands a collection with no owner to someone, once one is chosen", async () => {
    signIn(DANA);
    const fetch = serve({
      "GET /collections/7": collection({ owner: null, can_change_owner: true }),
      "GET /print-jobs/people": [{ id: 5, username: "winnie" }],
      "PUT /collections/7/owner": collection({
        owner: { id: 5, username: "winnie" },
        can_change_owner: true,
      }),
    });
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Change owner" }));
    const owner = await screen.findByRole("combobox", { name: "Owner" });
    expect(owner).toHaveDisplayValue("Choose an owner");
    expect(screen.getByRole("button", { name: "Save owner" })).toBeDisabled();
    await fireEvent.submit(owner.closest("form") as HTMLFormElement);
    expect(fetch.calls.some((call) => call.method === "PUT")).toBe(false);

    await user.selectOptions(owner, "winnie");
    await user.click(screen.getByRole("button", { name: "Save owner" }));

    expect(fetch.calls).toContainEqual({
      method: "PUT",
      path: "/collections/7/owner",
      body: { owner_id: 5 },
    });
    expect(await screen.findByText("winnie")).toBeVisible();
  });

  it("says why a new owner was refused", async () => {
    signIn(DANA);
    serve({
      "GET /collections/7": collection({ can_change_owner: true }),
      "GET /print-jobs/people": [{ id: 5, username: "winnie" }],
      "PUT /collections/7/owner": problems({
        owner_id: "winnie already has a collection called Sensor holders.",
      }),
    });
    render(DetailPage);
    const user = userEvent.setup();

    await user.click(await screen.findByRole("button", { name: "Change owner" }));
    await user.selectOptions(await screen.findByRole("combobox", { name: "Owner" }), "winnie");
    await user.click(screen.getByRole("button", { name: "Save owner" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "winnie already has a collection called Sensor holders.",
    );
    expect(screen.getByText("sam")).toBeVisible();
  });

  it("offers a Requester no owner change", async () => {
    serve({ "GET /collections/7": collection() });
    render(DetailPage);

    await screen.findByRole("heading", { name: "Sensor holders" });
    expect(screen.queryByRole("button", { name: "Change owner" })).toBeNull();
  });
});
