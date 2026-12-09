import { render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Collection, CollectionRequest, CollectionRow } from "#lib/api/collections.ts";
import type { HistoryEntry } from "#lib/api/requests.ts";
import type { Me } from "#lib/api/types.ts";
import { session } from "#lib/auth/session.svelte.ts";
import { historyDetail, historyTitle } from "#lib/requests/labels.ts";
import { blankForm, requestBody } from "#lib/requests/form.ts";
import { NO_TOTALS } from "../test/collection-fixtures.ts";
import { fakeFetch, me } from "../test/fixtures.ts";
import { request } from "../test/request-fixtures.ts";

const nav = vi.hoisted(() => ({
  page: { params: { id: "41" } as Record<string, string>, url: new URL("https://localhost/") },
  goto: vi.fn(),
}));
vi.mock("$app/state", () => ({ page: nav.page }));
vi.mock("$app/navigation", () => ({ goto: nav.goto }));

const NewPage = (await import("./requests/new/+page.svelte")).default;
const EditPage = (await import("./requests/[id]/edit/+page.svelte")).default;
const DetailPage = (await import("./requests/[id]/+page.svelte")).default;
const CollectionPage = (await import("./collections/[id]/+page.svelte")).default;

const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });
const DANA = me("editor", { id: 3, username: "dana" });

function choice(id: number, name: string, owner = "sam"): CollectionRow {
  return {
    id,
    name,
    owner: { id: 2, username: owner },
    last_activity: "2026-12-07T10:00:00Z",
    labels: [],
  };
}

const CHOICES = [choice(7, "Sensor holders"), choice(8, "Gifts")];

function signIn(user: Me): void {
  session.user = user;
  session.loaded = true;
}

function serve(routes: Record<string, unknown> = {}) {
  const fetch = fakeFetch(routes);
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

beforeEach(() => {
  signIn(SAM);
  nav.page.params = { id: "41" };
});
afterEach(() => {
  session.user = null;
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

describe("The collection picker on the request form", () => {
  it("offers the person's collections on a new request, narrowed as they type", async () => {
    serve({ "GET /collections": CHOICES });
    const user = userEvent.setup();
    render(NewPage);

    const find = await screen.findByLabelText("Find a collection");
    await user.click(find);
    const matches = screen.getByRole("list", { name: "Matching collections" });
    expect(
      within(matches)
        .getAllByRole("button")
        .map((b) => b.textContent?.trim()),
    ).toEqual(["Sensor holders", "Gifts"]);

    await user.type(find, "SENS");
    expect(within(matches).getAllByRole("button")).toHaveLength(1);
    await user.type(find, "zzz");
    expect(within(matches).getByText("No collection matches.")).toBeVisible();
  });

  it("is not on the form for someone who can't use collections", async () => {
    signIn(me("viewer", { id: 4, username: "vic", requester: false, has_requests: true }));
    const fetch = serve({ "GET /requests/41": request({ can_edit: true, needed_by: null }) });
    render(EditPage);

    await screen.findByRole("heading", { name: "Edit request" });
    expect(screen.queryByLabelText("Find a collection")).toBeNull();
    expect(fetch.calls.some((c) => c.path === "/collections")).toBe(false);
  });

  it("sends the collection picked on a new request", () => {
    const form = { ...blankForm(), collection: { id: 7, name: "Sensor holders" } };

    expect(requestBody(form).collection_id).toBe(7);
    expect("collection_id" in requestBody(blankForm())).toBe(false);
  });

  it("moves a request to another collection on request edit", async () => {
    const fetch = serve({
      "GET /requests/41": request({
        can_edit: true,
        needed_by: null,
        collection: { id: 7, name: "Sensor holders", can_open: true },
      }),
      "GET /collections": CHOICES,
      "PATCH /requests/41": request(),
    });
    const user = userEvent.setup();
    render(EditPage);

    expect(await screen.findByText("Sensor holders")).toBeVisible();
    await user.click(await screen.findByLabelText("Move to another collection"));
    await user.click(screen.getByRole("button", { name: "Gifts" }));
    await user.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() => expect(nav.goto).toHaveBeenCalled());
    const sent = fetch.calls.find((c) => c.method === "PATCH");
    expect(sent?.body).toMatchObject({ collection_id: 8 });
  });

  it("takes a request out of its collection on request edit", async () => {
    const fetch = serve({
      "GET /requests/41": request({
        can_edit: true,
        needed_by: null,
        collection: { id: 7, name: "Sensor holders", can_open: true },
      }),
      "GET /collections": CHOICES,
      "PATCH /requests/41": request(),
    });
    const user = userEvent.setup();
    render(EditPage);

    await user.click(await screen.findByRole("button", { name: "Remove Sensor holders" }));
    await user.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() => expect(nav.goto).toHaveBeenCalled());
    expect(fetch.calls.find((c) => c.method === "PATCH")?.body).toMatchObject({
      collection_id: null,
    });
  });

  it("shows why the server refused the collection", async () => {
    serve({
      "GET /requests/41": request({ can_edit: true, needed_by: null }),
      "GET /collections": CHOICES,
      "PATCH /requests/41": new Response(
        JSON.stringify({
          detail: { problems: { collection_id: "Choose one of your collections." } },
        }),
        { status: 422 },
      ),
    });
    const user = userEvent.setup();
    render(EditPage);

    await user.click(await screen.findByLabelText("Find a collection"));
    await user.click(screen.getByRole("button", { name: "Gifts" }));
    await user.click(screen.getByRole("button", { name: "Save changes" }));

    expect(await screen.findAllByText("Choose one of your collections.")).not.toHaveLength(0);
  });

  it("says when the collections couldn't be loaded", async () => {
    serve({ "GET /requests/41": request({ can_edit: true, needed_by: null }) });
    render(EditPage);

    expect(await screen.findByText("Your collections couldn't be loaded.")).toBeVisible();
  });

  it("shows each collection's owner to Editors and Admins", async () => {
    signIn({ ...DANA, requester: true });
    serve({
      "GET /collections": [choice(7, "Sensor holders"), choice(9, "Maya's", "maya")],
    });
    const user = userEvent.setup();
    render(NewPage);

    await user.click(await screen.findByLabelText("Find a collection"));

    expect(screen.getByRole("button", { name: "Maya's · maya" })).toBeVisible();
  });

  it("names a collection with no owner as such to Editors and Admins", async () => {
    signIn({ ...DANA, requester: true });
    serve({ "GET /collections": [{ ...choice(9, "Old gifts"), owner: null }] });
    const user = userEvent.setup();
    render(NewPage);

    await user.click(await screen.findByLabelText("Find a collection"));

    expect(screen.getByRole("button", { name: "Old gifts · No owner" })).toBeVisible();
  });

  it("closes the matches on Escape, and opens them again as the person types", async () => {
    serve({ "GET /collections": CHOICES });
    const user = userEvent.setup();
    render(NewPage);

    const find = await screen.findByLabelText("Find a collection");
    await user.click(find);
    expect(screen.getByRole("list", { name: "Matching collections" })).toBeVisible();

    await user.keyboard("{Escape}");
    expect(screen.queryByRole("list", { name: "Matching collections" })).toBeNull();
    expect(find).toHaveAttribute("aria-expanded", "false");

    await user.type(find, "Gi");
    expect(screen.getByRole("list", { name: "Matching collections" })).toBeVisible();
  });
});

describe("A request's collection on its page", () => {
  it("links the collection for those who may open it", async () => {
    serve({
      "GET /requests/41": request({
        collection: { id: 7, name: "Sensor holders", can_open: true },
      }),
    });
    render(DetailPage);

    const card = await screen.findByRole("region", { name: "Collection" });
    expect(within(card).getByRole("link", { name: "Sensor holders" })).toHaveAttribute(
      "href",
      "/collections/7",
    );
  });

  it("shows only the name of someone else's collection", async () => {
    serve({
      "GET /requests/41": request({ collection: { id: 9, name: "Dana's", can_open: false } }),
    });
    render(DetailPage);

    const card = await screen.findByRole("region", { name: "Collection" });
    expect(within(card).getByText("Dana's")).toBeVisible();
    expect(within(card).queryByRole("link")).toBeNull();
    expect(within(card).queryByRole("button")).toBeNull();
  });

  it("has no Collection card for a request in none that the person can't change", async () => {
    serve({ "GET /requests/41": request() });
    render(DetailPage);

    await screen.findByRole("heading", { name: "Wingspan insert" });
    expect(screen.queryByRole("region", { name: "Collection" })).toBeNull();
  });

  it("lets an Editor put a request in a collection from its page", async () => {
    signIn(DANA);
    const fetch = serve({
      "GET /requests/41": request({ can_change_collection: true }),
      "GET /collections": CHOICES,
      "PUT /requests/41/collection": request({
        can_change_collection: true,
        collection: { id: 8, name: "Gifts", can_open: true },
      }),
    });
    const user = userEvent.setup();
    render(DetailPage);

    const card = await screen.findByRole("region", { name: "Collection" });
    expect(within(card).getByText("In no collection")).toBeVisible();
    await user.click(within(card).getByRole("button", { name: "Put in a collection" }));
    await user.click(await within(card).findByLabelText("Find a collection"));
    await user.click(within(card).getByRole("button", { name: /^Gifts/ }));
    await user.click(within(card).getByRole("button", { name: "Save collection" }));

    expect(await within(card).findByRole("link", { name: "Gifts" })).toBeVisible();
    expect(fetch.calls.find((c) => c.method === "PUT")?.body).toEqual({ collection_id: 8 });
  });

  it("takes a request out from its page, and says why a change was refused", async () => {
    serve({
      "GET /requests/41": request({
        can_change_collection: true,
        collection: { id: 7, name: "Sensor holders", can_open: true },
      }),
      "GET /collections": CHOICES,
      "PUT /requests/41/collection": new Response(
        JSON.stringify({
          detail: { problems: { collection_id: "Choose one of your collections." } },
        }),
        { status: 422 },
      ),
    });
    const user = userEvent.setup();
    render(DetailPage);

    const card = await screen.findByRole("region", { name: "Collection" });
    await user.click(within(card).getByRole("button", { name: "Change collection" }));
    await user.click(await within(card).findByRole("button", { name: "Remove Sensor holders" }));
    await user.click(within(card).getByRole("button", { name: "Save collection" }));

    expect(await within(card).findByRole("alert")).toHaveTextContent(
      "Choose one of your collections.",
    );
    await user.click(within(card).getByRole("button", { name: "Cancel" }));
    expect(within(card).getByRole("link", { name: "Sensor holders" })).toBeVisible();
  });
});

describe("Collection history entries", () => {
  function entry(fields: Partial<HistoryEntry>): HistoryEntry {
    return {
      kind: "collection_added",
      username: "sam",
      token_name: null,
      at: "2026-12-07T10:00:00Z",
      fields: null,
      from_value: null,
      to_value: null,
      note: null,
      automatic: false,
      printer_name: null,
      from_collection: null,
      to_collection: null,
      ...fields,
    };
  }

  it("say what was put in, moved and taken out, with the collections' names", () => {
    const added = entry({ to_collection: "Sensor holders" });
    const moved = entry({
      kind: "collection_moved",
      from_collection: "Sensor holders",
      to_collection: "Gifts",
    });
    const removed = entry({ kind: "collection_removed", from_collection: "Gifts" });

    expect([added, moved, removed].map((e) => historyTitle(e))).toEqual([
      "Put in a collection by sam",
      "Moved to another collection by sam",
      "Taken out of a collection by sam",
    ]);
    expect([added, moved, removed].map(historyDetail)).toEqual([
      "Sensor holders",
      "Sensor holders → Gifts",
      "Gifts",
    ]);
  });
});

describe("A collection's requests on its page", () => {
  function inCollection(fields: Partial<CollectionRequest>): CollectionRequest {
    return {
      id: 41,
      title: "Holder v1",
      status: "queued",
      requester: "sam",
      can_open: true,
      filament_cost: null,
      ...fields,
    };
  }

  function collection(fields: Partial<Collection> = {}): Collection {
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
      ...fields,
    };
  }

  beforeEach(() => {
    nav.page.params = { id: "7" };
  });

  it("lists them with their status, linking only those the person may open", async () => {
    serve({
      "GET /collections/7": collection({
        requests: [
          inCollection({
            id: 42,
            title: "Holder v2",
            status: "submitted",
            requester: "ben",
            can_open: false,
          }),
          inCollection({}),
        ],
      }),
    });
    render(CollectionPage);

    const list = await screen.findByRole("list", { name: "Requests in this collection" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows[0]).toHaveTextContent(/Holder v2.*ben.*Submitted/);
    expect(within(rows[0]).queryByRole("link")).toBeNull();
    expect(within(rows[1]).getByRole("link", { name: "Holder v1" })).toHaveAttribute(
      "href",
      "/requests/41",
    );
    expect(rows[1]).toHaveTextContent(/Queued/);
  });

  it("shows each one's filament cost, other people's included, once a print job has ended", async () => {
    serve({
      "GET /collections/7": collection({
        requests: [
          inCollection({
            id: 42,
            title: "Holder v2",
            requester: "ben",
            can_open: false,
            filament_cost: { known_minor: 80, unpriced_grams: 10, provisional: true },
          }),
          inCollection({
            filament_cost: { known_minor: 300, unpriced_grams: 0, provisional: false },
          }),
          inCollection({ id: 43, title: "Holder v3" }),
        ],
      }),
    });
    render(CollectionPage);

    const list = await screen.findByRole("list", { name: "Requests in this collection" });
    const rows = within(list).getAllByRole("listitem");
    expect(within(rows[0]).getByText("about $0.80 + 10 g with no price")).toBeVisible();
    expect(within(rows[1]).getByText("$3.00")).toBeVisible();
    expect(within(rows[2]).queryByText("Filament cost")).toBeNull();
  });

  it("says when it has none", async () => {
    serve({ "GET /collections/7": collection() });
    render(CollectionPage);

    expect(await screen.findByText(/No requests yet/)).toBeVisible();
  });

  it("asks before deleting, saying how many requests it holds", async () => {
    for (const [requests, said] of [
      [[inCollection({})], "Delete Sensor holders? Its 1 request is kept, just taken out of it."],
      [
        [inCollection({}), inCollection({ id: 42 })],
        "Delete Sensor holders? Its 2 requests are kept, just taken out of it.",
      ],
    ] as const) {
      serve({ "GET /collections/7": collection({ requests: [...requests] }) });
      const user = userEvent.setup();
      const { unmount } = render(CollectionPage);

      await user.click(await screen.findByRole("button", { name: "Delete" }));

      expect(screen.getByText(said)).toBeVisible();
      unmount();
    }
  });

  it("counts its requests and print jobs together before deleting", async () => {
    const job = {
      id: 3,
      printer_name: "P1S",
      name: "Clip test",
      started_at: "2026-12-06T10:00:00Z",
      ended_at: "2026-12-06T11:00:00Z",
      result: "finished" as const,
      grams_used: null,
    };
    for (const [requests, jobs, said] of [
      [
        1,
        1,
        "Delete Sensor holders? Its 1 request and 1 print job are kept, just taken out of it.",
      ],
      [
        3,
        2,
        "Delete Sensor holders? Its 3 requests and 2 print jobs are kept, just taken out of it.",
      ],
    ] as const) {
      serve({
        "GET /collections/7": collection({
          requests: Array.from({ length: requests }, (_, i) => inCollection({ id: 41 + i })),
          print_jobs: Array.from({ length: jobs }, (_, i) => ({ ...job, id: 3 + i })),
        }),
      });
      const user = userEvent.setup();
      const { unmount } = render(CollectionPage);

      await user.click(await screen.findByRole("button", { name: "Delete" }));

      expect(screen.getByText(said)).toBeVisible();
      unmount();
    }
  });
});
