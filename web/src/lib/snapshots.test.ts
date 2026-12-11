import { afterEach, describe, expect, it, vi } from "vitest";

const nav = vi.hoisted(() => ({ navigating: { type: null as string | null } }));
vi.mock("$app/state", () => ({ navigating: nav.navigating }));

const { notOnReload } = await import("#lib/snapshots.ts");

/** Loads the document the way `how` says, as the browser's navigation entry reports it. */
function documentLoadedBy(how: NavigationTimingType | null): void {
  vi.spyOn(performance, "getEntriesByType").mockReturnValue(
    how === null ? [] : [{ type: how } as PerformanceNavigationTiming],
  );
}

/** A page's snapshot, and what it was restored with. */
function pageSnapshot() {
  const restored: string[] = [];
  const snapshot = notOnReload<string>({
    capture: () => "kept",
    restore: (value) => restored.push(value),
  });
  return { snapshot, restored };
}

afterEach(() => {
  vi.restoreAllMocks();
  nav.navigating.type = null;
});

describe("notOnReload", () => {
  it("captures what the page captures", () => {
    documentLoadedBy("reload");

    expect(pageSnapshot().snapshot.capture()).toBe("kept");
  });

  it("skips the restore made while a reloaded document starts", () => {
    documentLoadedBy("reload");
    const { snapshot, restored } = pageSnapshot();

    snapshot.restore("left");

    expect(restored).toEqual([]);
  });

  it("restores on Back or Forward later in a reloaded document", () => {
    documentLoadedBy("reload");
    nav.navigating.type = "popstate";
    const { snapshot, restored } = pageSnapshot();

    snapshot.restore("left");

    expect(restored).toEqual(["left"]);
  });

  it.each<NavigationTimingType | null>(["back_forward", "navigate", null])(
    "restores while a document loaded by %s starts",
    (how) => {
      documentLoadedBy(how);
      const { snapshot, restored } = pageSnapshot();

      snapshot.restore("left");

      expect(restored).toEqual(["left"]);
    },
  );
});
