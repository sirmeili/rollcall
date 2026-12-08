// The npm audit policy: every advisory fails CI except the exceptions the owner approved
// (CODING_STANDARDS.md, Approved exceptions). Each exception names the advisory and the
// highest severity accepted, so CI fails again if the advisory is raised.

const TAR_TEMPLATES = "build time only; Capacitor extracts only its own bundled templates";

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
  // tar, via @capacitor/cli: the advisories published 2026-12-02, fixed only in tar 8
  // (one in 7.5.24, under 7 days old). Approved 2026-12-01.
  "GHSA-mhqm-9wj8-w7r4": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-jmj2-9c5q-vw73": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-hqgx-p3r3-2cfg": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-gvrf-jx37-rjv5": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-6wwr-g865-f46r": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-4pf9-5fpx-xmr6": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-3wwj-8j6r-q339": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-98v3-7xjr-fg83": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-wpwg-r92p-fjjh": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-rgjp-p5j7-w36x": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-qv2w-fc3h-pm27": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-p96f-8xj2-g85p": {
    severity: "moderate",
    reason: TAR_TEMPLATES,
  },
  "GHSA-mpg7-vg3p-wc3m": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-ffhw-4r4q-5cwv": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-7c32-79xj-j3jp": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-72fp-85cc-g945": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-ph3c-p786-j4rp": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  // tar, via @capacitor/cli: two more advisories published 2026-12-02, fixed only in
  // tar 8.0.0 (under 7 days old, and outside Capacitor's ^7.5.3). Approved 2026-12-02.
  "GHSA-xm6h-2993-3ch9": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-9hmx-4f52-v64x": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  // tar, via @capacitor/cli: published 2026-12-05, fixed only in tar 8.0.0 (outside
  // Capacitor's ^7.5.3). Approved 2026-12-05.
  "GHSA-9239-v992-p74f": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  // tar, via @capacitor/cli: two advisories published 2026-12-07, fixed only in tar 8.0.0
  // (outside Capacitor's ^7.5.3). Approved 2026-12-08.
  "GHSA-5qxq-cgm8-6j7r": {
    severity: "high",
    reason: TAR_TEMPLATES,
  },
  "GHSA-343g-5v7x-x325": {
    severity: "high",
    reason: TAR_TEMPLATES,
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
