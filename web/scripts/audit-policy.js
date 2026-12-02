// The npm audit policy: every advisory fails CI except the exceptions the owner approved
// (CODING_STANDARDS.md, Approved exceptions). Each exception names the advisory and the
// highest severity accepted, so CI fails again if the advisory is raised.

/** @type {Record<string, { severity: string, reason: string }>} */
export const APPROVED = {
  // deepmerge, via @sveltejs/vite-plugin-svelte (required by SvelteKit). Approved 2026-11-05.
  "GHSA-gcqx-w48m-w2h4": {
    severity: "low",
    reason: "build-time only, merges our own config; never shipped to browsers",
  },
  // picomatch, via vite, vitest and svelte-check (fdir, tinyglobby). Approved 2026-11-17.
  "GHSA-fc5q-39xc-vjpf": {
    severity: "high",
    reason: "build and test time only, matches our own globs; never shipped to browsers",
  },
  // tar, via @capacitor/cli. Approved 2026-12-01.
  "GHSA-25mm-r35j-6hgm": {
    severity: "high",
    reason: "the bug is in UnpackSync; Capacitor only calls async extract on its own templates",
  },
};

/** @type {Record<string, number>} */
const RANK = { info: 0, low: 1, moderate: 2, high: 3, critical: 4 };

/**
 * The advisories in an `npm audit --json` report that are not approved.
 * @param {{ vulnerabilities?: Record<string, { via: Array<unknown> }> }} report
 * @returns {string[]}
 */
export function unapproved(report) {
  const problems = new Set();
  for (const [name, vulnerability] of Object.entries(report.vulnerabilities ?? {})) {
    for (const via of vulnerability.via) {
      if (!via || typeof via !== "object") continue; // depends on another vulnerable package
      const { url = "", title = "", severity = "critical" } = /** @type {any} */ (via);
      const approved = APPROVED[String(url).split("/").pop() ?? ""];
      if (!approved || (RANK[severity] ?? 4) > (RANK[approved.severity] ?? 0)) {
        problems.add(`${name}: ${title} (${severity}) ${url}`);
      }
    }
  }
  return [...problems];
}
