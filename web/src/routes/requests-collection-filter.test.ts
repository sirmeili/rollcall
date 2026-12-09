import { render, screen, waitFor, within } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CollectionRow } from "#lib/api/collections.ts";
import { requestQuery } from "#lib/api/requests.ts";
import type { Me } from "#lib/api/types.ts";
import { viewport } from "#lib/viewport.svelte.ts";
import { me } from "../test/fixtures.ts";
import { row } from "../test/request-fixtures.ts";

const api = vi.hoisted(() => ({ listRequests: vi.fn(), listCollections: vi.fn() }));
vi.mock("#lib/api/requests.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/requests.ts")>()),
  listRequests: api.listRequests,
}));
vi.mock("#lib/api/collections.ts", async (original) => ({
  ...(await original<typeof import("#lib/api/collections.ts")>()),
  listCollections: api.listCollections,
}));

const { session } = await import("#lib/auth/session.svelte.ts");
const ListPage = (await import("./requests/+page.svelte")).default;

const SAM = me("viewer", { id: 2, username: "sam", requester: true, has_requests: true });
const DANA = me("editor", { id: 3, username: "dana" });
const VIC = me("viewer", { id: 4, username: "vic" });
const FRANK = me("admin", { id: 1, username: "frank", requester: true });

function collection(id: number, name: string, owner: string | null = "sam"): CollectionRow {
  return {
    id,
    name,
    owner: owner === null ? null : { id: 2, username: owner },
    last_activity: "2026-12-07T10:00:00Z",
    labels: [],
  };
}

function signIn(user: Me): void {
  session.user = user;
  session.loaded = true;
}

function lastQuery(): unknown {
  return api.listRequests.mock.lastCall?.[0];
}

function options(select: HTMLElement): string[] {
  return within(select)
    .getAllByRole("option")
    .map((option) => option.textContent?.trim() ?? "");
}

beforeEach(() => {
  viewport().phone = false;
  api.listRequests.mockResolvedValue([row()]);
  api.listCollections.mockResolvedValue([collection(7, "Sensor holders"), collection(8, "Gifts")]);
});
afterEach(() => {
  vi.resetAllMocks();
});

describe("Requests collection filter", () => {
  it("lets a Requester keep one of their collections' requests, on both tabs", async () => {
    signIn(SAM);
    render(ListPage);

    const filter = await screen.findByRole("combobox", { name: "Collection" });
    expect(options(filter)).toEqual(["All collections", "Sensor holders", "Gifts"]);
    expect(filter).toHaveValue("");

    await userEvent.selectOptions(filter, "Gifts");
    await waitFor(() =>
      expect(lastQuery()).toEqual({ tab: "active", statuses: [], mine: false, collection: 8 }),
    );

    await userEvent.click(screen.getByRole("button", { name: "Closed" }));
    expect(screen.getByRole("combobox", { name: "Collection" })).toHaveValue("8");
    expect(lastQuery()).toEqual({ tab: "closed", statuses: [], mine: false, collection: 8 });

    await userEvent.selectOptions(filter, "All collections");
    expect(lastQuery()).toEqual({ tab: "closed", statuses: [], mine: false });
  });

  it("names each collection's owner for Editors and Admins, who see every one", async () => {
    signIn(DANA);
    api.listCollections.mockResolvedValue([
      collection(7, "Sensor holders", "sam"),
      collection(9, "Sensor holders", "maya"),
      collection(10, "Spares", null),
    ]);
    render(ListPage);

    const filter = await screen.findByRole("combobox", { name: "Collection" });
    expect(options(filter)).toEqual([
      "All collections",
      "Sensor holders · sam",
      "Sensor holders · maya",
      "Spares · No owner",
    ]);
  });

  it("isn't offered to someone who can't use collections", async () => {
    signIn(VIC);
    render(ListPage);

    await screen.findByText(/^request · /);
    expect(screen.queryByRole("combobox", { name: "Collection" })).toBeNull();
    expect(api.listCollections).not.toHaveBeenCalled();
  });

  it("isn't offered to someone with no collections", async () => {
    signIn(SAM);
    api.listCollections.mockResolvedValue([]);
    render(ListPage);

    await screen.findByText(/^request · /);
    await waitFor(() => expect(api.listCollections).toHaveBeenCalled());
    expect(screen.queryByRole("combobox", { name: "Collection" })).toBeNull();
  });

  it("says when nothing in the collection matches, on either tab", async () => {
    signIn(SAM);
    api.listRequests.mockResolvedValue([]);
    render(ListPage);

    await userEvent.selectOptions(
      await screen.findByRole("combobox", { name: "Collection" }),
      "Gifts",
    );
    await userEvent.click(screen.getByRole("button", { name: "Closed" }));

    expect(await screen.findByRole("heading", { name: "No matching requests" })).toBeVisible();
    expect(screen.getByText("Pick another collection to see more.")).toBeVisible();
  });

  it("leaves the filter out when the collections can't be loaded", async () => {
    signIn(SAM);
    api.listCollections.mockRejectedValue(new Error("offline"));
    render(ListPage);

    await screen.findByText(/^request · /);
    await waitFor(() => expect(api.listCollections).toHaveBeenCalled());
    expect(screen.queryByRole("combobox", { name: "Collection" })).toBeNull();
  });

  it("points to the other filters too when they are on", async () => {
    signIn(FRANK);
    api.listRequests.mockResolvedValue([]);
    render(ListPage);

    await userEvent.click(await screen.findByRole("button", { name: "Only mine" }));
    await userEvent.selectOptions(
      await screen.findByRole("combobox", { name: "Collection" }),
      "Gifts · sam",
    );

    expect(
      await screen.findByText("Pick another collection or change the other filters to see more."),
    ).toBeVisible();
  });

  it("shows no failure from a load the collection filter has moved on from", async () => {
    signIn(SAM);
    let fail!: (error: Error) => void;
    api.listRequests.mockReturnValueOnce(new Promise((_, reject) => (fail = reject)));
    render(ListPage);

    await userEvent.selectOptions(
      await screen.findByRole("combobox", { name: "Collection" }),
      "Gifts",
    );
    await screen.findByText(/^request · /);
    fail(new Error("offline"));
    await new Promise((settled) => setTimeout(settled, 20));

    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText(/^request · /)).toBeVisible();
  });

  it("asks the API for the collection's requests only", () => {
    expect(requestQuery({ tab: "closed", statuses: [], mine: false, collection: 8 })).toBe(
      "?tab=closed&collection=8",
    );
  });
});
