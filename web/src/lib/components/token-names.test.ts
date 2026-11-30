import { render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { HistoryEntry } from "#lib/api/requests.ts";
import type { ShoppingHistoryEntry } from "#lib/api/shopping.ts";
import CurrentLink from "#lib/components/products/CurrentLink.svelte";
import RequestHistory from "#lib/components/requests/RequestHistory.svelte";
import ItemReasons from "#lib/components/shopping/ItemReasons.svelte";
import ShoppingHistory from "#lib/components/shopping/ShoppingHistory.svelte";
import SuggestionsSection from "#lib/components/shopping/SuggestionsSection.svelte";
import { STORE, handItem, handReason, link, suggestion } from "../../test/shopping-fixtures.ts";

// Wherever a person's name shows for a record a machine token can make, a token's name or,
// when the server can't name the token, "a token" shows instead (#341).

function historyEntry(fields: Partial<HistoryEntry>): HistoryEntry {
  return {
    kind: "status_changed",
    username: null,
    token_name: null,
    at: "2026-11-18T10:00:00Z",
    fields: null,
    from_value: "submitted",
    to_value: "approved",
    note: null,
    automatic: false,
    printer_name: null,
    ...fields,
  };
}

function shoppingEntry(by: string): ShoppingHistoryEntry {
  return {
    action: "ordered",
    spools: 2,
    size_g: null,
    on_order: 2,
    by,
    at: "2026-11-21T12:00:00Z",
  };
}

describe("RequestHistory", () => {
  it("names the machine token that made an entry, or a token when none was recorded", () => {
    render(RequestHistory, {
      props: {
        history: [
          historyEntry({ token_name: "Kitchen HA" }),
          historyEntry({ kind: "priority_changed", token_name: "a token" }),
          historyEntry({ to_value: "queued", from_value: "approved", automatic: true }),
          historyEntry({ kind: "submitted", username: "sam" }),
        ],
      },
    });

    expect(screen.getByText("Approved by Kitchen HA")).toBeInTheDocument();
    expect(screen.getByText("Priority changed by a token")).toBeInTheDocument();
    expect(screen.getByText("Queued automatically")).toBeInTheDocument();
    expect(screen.getByText("Submitted by sam")).toBeInTheDocument();
  });
});

describe("ShoppingHistory", () => {
  it("names the machine token that made an entry, or a token", () => {
    render(ShoppingHistory, { props: { entries: [shoppingEntry("Kitchen HA")] } });
    expect(screen.getByText(/^Kitchen HA · /)).toBeInTheDocument();
  });

  it("shows a token when the server can't name it", () => {
    render(ShoppingHistory, { props: { entries: [shoppingEntry("a token")] } });
    expect(screen.getByText(/^a token · /)).toBeInTheDocument();
  });
});

describe("ItemReasons", () => {
  it("names the machine token that added spools by hand, or a token", () => {
    const item = handItem(4, "Red PETG", [
      handReason(1, 2, "Kitchen HA"),
      handReason(2, 1, "a token"),
    ]);
    render(ItemReasons, {
      props: {
        item,
        storeAddress: STORE,
        onremove: vi.fn(),
        onchanged: vi.fn(),
        ondismiss: vi.fn(),
      },
    });
    expect(screen.getByText("Added by hand by Kitchen HA · 2 spools")).toBeInTheDocument();
    expect(screen.getByText("Added by hand by a token · 1 spool")).toBeInTheDocument();
  });
});

describe("SuggestionsSection", () => {
  it("names the machine token that made a suggestion", () => {
    render(SuggestionsSection, {
      props: {
        suggestions: [suggestion(1, { by: "Agent" })],
        onadd: vi.fn(),
        ondismiss: vi.fn(),
        busy: false,
      },
    });
    expect(screen.getByText(/suggested by Agent/)).toBeInTheDocument();
  });
});

describe("CurrentLink", () => {
  it("names the machine token that linked a product by hand", () => {
    const byHand = link({
      how: "hand",
      linked_by: "Kitchen HA",
      linked_at: "2026-11-17T12:00:00Z",
    });
    render(CurrentLink, { props: { link: byHand, change: undefined, entry: undefined, me: "" } });
    expect(screen.getByText(/^Linked by hand by Kitchen HA, /)).toBeInTheDocument();
  });
});
