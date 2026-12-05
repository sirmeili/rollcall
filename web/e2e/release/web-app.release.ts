// The release specs for the checklist's Web app section (docs/checklist.md), run against the
// candidate's image in the Release workflow on the stack e2e/release/stack.ts starts and seeds.
// Each test is named for the step id it took over.

import { expect, test, type Page } from "@playwright/test";
import { failOnBrowserErrors, signIn } from "../helpers.ts";
import {
  ADMIN,
  BLACK,
  EXPECTED_VERSION,
  PASSWORD,
  RED,
  REQUESTER,
  REQUEST_TITLE,
  SCANNER,
} from "./seeded.ts";

failOnBrowserErrors();

async function open(page: Page, name: string): Promise<void> {
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name }).click();
  await expect(page.getByRole("heading", { level: 1, name })).toBeVisible();
  await expect(page.getByText("Loading…")).toHaveCount(0);
}

test("step 57: an Admin signs in, every page opens with its data, and signs out", async ({
  page,
}) => {
  await page.goto("/");
  await signIn(page, ADMIN, PASSWORD);

  // Inventory shows the stock.
  await expect(page.getByRole("heading", { name: BLACK.name })).toBeVisible();
  await expect(page.getByRole("heading", { name: RED.name })).toBeVisible();

  await open(page, "Spools");
  // Later release specs may add spools, so the total is not fixed.
  await expect(page.getByText(/^Showing 1–\d+ of \d+$/)).toBeVisible();
  await expect(
    page.getByRole("link", { name: new RegExp(`${BLACK.name} #`) }).first(),
  ).toBeVisible();
  await expect(page.getByRole("link", { name: new RegExp(`${RED.name} #`) }).first()).toBeVisible();

  await open(page, "Products");
  const threshold = (name: string) =>
    page.getByRole("spinbutton", { name: `Low-stock threshold for ${name}` });
  await expect(threshold(BLACK.name)).toHaveValue(String(BLACK.threshold));
  await expect(threshold(RED.name)).toBeVisible();

  await open(page, "Catalog");

  await open(page, "Requests");
  await expect(page.getByText(REQUEST_TITLE)).toBeVisible();

  await open(page, "Review");

  await open(page, "Shopping list");
  await expect(page.getByText(BLACK.name)).toBeVisible();

  await open(page, "Activity");
  await expect(page.getByText(SCANNER.name).first()).toBeVisible();

  await open(page, "Devices");
  await expect(page.getByText(SCANNER.name)).toBeVisible();

  await open(page, "Users");
  await expect(page.getByText(ADMIN, { exact: true })).toBeVisible();
  await expect(page.getByText(REQUESTER, { exact: true })).toBeVisible();

  await open(page, "Settings");

  // Account shows the server's version, and no app version in a browser.
  await page.getByRole("link", { name: ADMIN }).click();
  await expect(
    page.getByText(`RollCall server ${EXPECTED_VERSION}`, { exact: true }),
  ).toBeVisible();
  await expect(page.getByText(/^RollCall app /)).toHaveCount(0);

  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
});
