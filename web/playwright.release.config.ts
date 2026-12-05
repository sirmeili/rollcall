// The release specs (e2e/release/*.release.ts): run against a release candidate's image on a
// stack that is already running and seeded (e2e/release/stack.ts), never against a server
// this config starts. No retries, so a flaky spec is seen, not hidden (docs/testing.md).

import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "e2e/release",
  testMatch: "**/*.release.ts",
  outputDir: "test-results/release",
  fullyParallel: false,
  workers: 1,
  forbidOnly: true,
  retries: 0,
  reporter: process.env.CI
    ? [["list"], ["html", { open: "never", outputFolder: "playwright-report/release" }]]
    : "list",
  use: {
    baseURL: process.env.RELEASE_URL ?? "http://127.0.0.1:8001",
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
});
