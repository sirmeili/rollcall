// The release specs for the checklist's Server section (docs/checklist.md), run against the
// candidate's image on the test server's own Compose file (e2e/release/stack.ts). Each test
// is named for the step id it took over.

import { expect, test } from "@playwright/test";
import { failOnBrowserErrors, signIn } from "../helpers.ts";
import { ADMIN, PASSWORD } from "./seeded.ts";

failOnBrowserErrors();

test("step 63: the test server's stack reaches nobody: no email, Home Assistant or printers", async ({
  page,
}) => {
  await page.goto("/login?next=%2Fsettings");
  await signIn(page, ADMIN, PASSWORD);
  await expect(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible();

  await expect(page.getByText("Email is off until an SMTP host is set.")).toBeVisible();

  const ha = page.getByRole("form", { name: "Home Assistant" });
  await expect(ha.getByLabel("MQTT broker", { exact: true })).toHaveValue("");
  await expect(ha.getByLabel("Home Assistant address", { exact: true })).toHaveValue("");
  await ha.getByRole("button", { name: "Test", exact: true }).click();
  const results = ha.getByRole("list", { name: "Test results" });
  await expect(results).toContainText("No broker set");
  await expect(results).toContainText("No address and token set");

  await page.goto("/devices");
  await expect(page.getByText(/^No printers yet\./)).toBeVisible();
});
