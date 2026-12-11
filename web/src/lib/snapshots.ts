import type { Snapshot } from "@sveltejs/kit";
import { navigating } from "$app/state";

/** Whether the browser loaded this document by a reload. */
function reloaded(): boolean {
  const [entry] = performance.getEntriesByType("navigation") as PerformanceNavigationTiming[];
  return entry?.type === "reload";
}

/**
 * A page's snapshot that brings its filters back on Back and Forward, but not on a reload,
 * which starts at the defaults. SvelteKit keeps snapshots across a reload and restores the
 * reloaded page's while the document starts, with no navigation under way; that restore is
 * skipped. Back and Forward later in the same document restore during their navigation, and
 * a Back or Forward that loads the document again is not a reload, so both still restore.
 */
export function notOnReload<T>(snapshot: Snapshot<T>): Snapshot<T> {
  return {
    capture: snapshot.capture,
    restore: (value) => {
      if (reloaded() && navigating.type === null) return;
      snapshot.restore(value);
    },
  };
}
