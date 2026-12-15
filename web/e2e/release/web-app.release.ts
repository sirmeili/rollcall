// The release specs for the checklist's Web app section (docs/checklist.md), run against the
// candidate's image in the Release workflow on the stack e2e/release/stack.ts starts and seeds.
// Each test is named for the step id it took over.

import { expect, test, type Locator, type Page } from "@playwright/test";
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
  // Each product is a row that expands to show its fields.
  const row = (name: string) => page.getByRole("button", { name: new RegExp(`^${name}`) });
  await row(BLACK.name).click();
  await expect(
    page.getByRole("spinbutton", { name: `Low-stock threshold for ${BLACK.name}` }),
  ).toHaveValue(String(BLACK.threshold));
  await expect(row(RED.name)).toBeVisible();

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

test("step 58: a spool added by hand records an action, and undoing it puts the spool back", async ({
  page,
}) => {
  await page.goto("/login?next=%2Fspools");
  await signIn(page, ADMIN, PASSWORD);
  await page.getByRole("link", { name: "Add spool by hand" }).click();
  await page.getByLabel("One I already have").check();
  const product = page.getByRole("combobox", { name: "Product" });
  const options = await product.locator("option").allTextContents();
  await product.selectOption({ label: options.find((o) => o.startsWith(RED.name)) });
  await page.getByRole("button", { name: "Add spool" }).click();

  await expect(page).toHaveURL(/\/spools\/\d+$/);
  const spool = `${RED.name} #${/\/spools\/(\d+)$/.exec(page.url())?.[1]}`;
  await expect(page.getByRole("heading", { level: 1, name: RED.name })).toBeVisible();
  await expect(page.getByText("Sealed", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Mark opened" }).click();
  await expect(page.getByRole("status")).toHaveText("Recorded.");
  await expect(page.getByText("Open", { exact: true })).toBeVisible();

  await open(page, "Activity");
  const opened = page
    .getByRole("listitem")
    .filter({ hasText: spool })
    .filter({ hasText: "Opened" });
  await expect(opened).toBeVisible();
  await expect(opened.getByRole("button", { name: `Undo Opened on ${spool}` })).toBeVisible();

  await opened.getByRole("link", { name: spool }).click();
  await page.getByRole("button", { name: /^Undo Opened/ }).click();
  await expect(page.getByText("Undid “Opened”.")).toBeVisible();
  await expect(page.getByText("Sealed", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Mark opened" })).toBeVisible();

  await open(page, "Activity");
  await expect(opened).toContainText("Undone");
  await expect(opened.getByRole("button", { name: /^Undo/ })).toHaveCount(0);
});

// A model file and a photo, as small as the server takes them.
const MODEL = {
  name: "release-hook.stl",
  mimeType: "model/stl",
  buffer: Buffer.from(
    "solid hook\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\n" +
      "endloop\nendfacet\nendsolid hook\n",
  ),
};
const PHOTO = {
  name: "release-hook.png",
  mimeType: "image/png",
  buffer: Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
    "base64",
  ),
};

/** Make a move on a request's page, confirming it in its dialog. */
async function move(page: Page, action: string, fill?: (dialog: Locator) => Promise<void>) {
  await page
    .getByRole("group", { name: "Move this request" })
    .getByRole("button", { name: action })
    .click();
  const dialog = page.getByRole("dialog");
  await fill?.(dialog);
  await dialog.getByRole("button", { name: action }).click();
  await expect(dialog).toHaveCount(0);
}

test("step 59: a Requester's print request goes through to Done with a photo, holding a spool until then", async ({
  page,
  browser,
}) => {
  const title = "Release check hook";

  // The Requester, in a private window.
  const window = await browser.newContext();
  const requester = await window.newPage();
  await requester.goto("/login?next=%2Frequests%2Fnew");
  await signIn(requester, REQUESTER, PASSWORD);
  await requester.getByLabel("Title").fill(title);
  const chooser = requester.waitForEvent("filechooser");
  await requester.getByRole("button", { name: "Choose file" }).click();
  await (await chooser).setFiles(MODEL);
  await expect(requester.getByText(`${MODEL.name} uploaded.`)).toBeAttached();
  await requester.getByLabel("Add filament").fill(RED.name);
  await requester.getByRole("button", { name: `Add ${RED.name}` }).click();
  await requester.getByRole("button", { name: "Submit request" }).click();
  await expect(requester).toHaveURL(/\/requests\/\d+$/);
  const url = new URL(requester.url()).pathname;
  await expect(requester.getByRole("heading", { level: 1, name: title })).toBeVisible();
  await expect(requester.getByText("Status: Submitted")).toBeVisible();

  // The Admin approves it, with grams for its filament: a spool is held for it.
  await page.goto(`/login?next=${encodeURIComponent(url)}`);
  await signIn(page, ADMIN, PASSWORD);
  await expect(page.getByRole("heading", { level: 1, name: title })).toBeVisible();
  await expect(page.getByRole("link", { name: `Download ${MODEL.name}` })).toBeVisible();
  await move(page, "Approve", (dialog) => dialog.getByLabel(RED.name).fill("40"));
  await expect(page.getByText("Status: Queued")).toBeVisible();
  const held = page.getByRole("list", { name: `Holds for ${RED.name}` }).getByRole("link");
  await expect(held).toHaveText(/^Spool #\d+$/);
  const spool = (await held.getAttribute("href")) ?? "";

  const holds = async (holding: boolean) => {
    await page.goto(spool);
    const holder = page.getByRole("link", { name: title }).and(page.locator(`[href="${url}"]`));
    await expect(holder).toHaveCount(holding ? 1 : 0);
    await page.goto(url);
    await expect(page.getByRole("heading", { level: 1, name: title })).toBeVisible();
  };
  await holds(true);

  await move(page, "Start printing");
  await expect(page.getByText("Status: Printing")).toBeVisible();
  await holds(true);
  await move(page, "Mark Done", async (dialog) => {
    await dialog.locator('input[type="file"]').setInputFiles(PHOTO);
    await expect(dialog.getByText(PHOTO.name)).toBeVisible();
  });
  await expect(page.getByText("Status: Done")).toBeVisible();
  await expect(page.getByRole("img", { name: PHOTO.name })).toBeVisible();
  await holds(false);

  // The Requester's page shows each stage and the photo.
  await requester.reload();
  await expect(requester.getByText("Status: Done")).toBeVisible();
  const history = requester.getByRole("region", { name: "History" });
  await expect(history.getByRole("listitem")).toHaveText([
    /Photo added .*release-hook\.png/,
    /Marked Done .*Printing → Done/,
    /Started printing .*Queued → Printing/,
    /Queued .*Approved → Queued/,
    /Approved .*Submitted → Approved/,
    /Submitted by release-requester/,
  ]);
  await expect(requester.getByRole("img", { name: PHOTO.name })).toBeVisible();
  await window.close();
});

test("step 60: a product below its low-stock threshold is ordered, dismissed and brought back, with its history", async ({
  page,
}) => {
  await page.goto("/login?next=%2Fshopping-list");
  await signIn(page, ADMIN, PASSWORD);
  await expect(page.getByRole("heading", { level: 1, name: "Shopping list" })).toBeVisible();
  const item = page.getByRole("listitem").filter({ hasText: BLACK.name });
  // With 1 sealed spool and a low-stock threshold of 2, the list asks for 2 spools.
  const toBuy = 2;
  await expect(item).toContainText(`${toBuy} to buy`);

  await item.getByRole("button", { name: "Ordered" }).click();
  const ordered = item.getByRole("form", { name: `Ordered ${BLACK.name}` });
  await ordered.getByLabel("Spools ordered").fill(String(toBuy));
  await ordered.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("list", { name: "On order" })).toContainText(BLACK.name);

  await item.getByRole("button", { name: "Dismiss" }).click();
  await expect(item).toHaveCount(0);

  await page.getByRole("button", { name: "Dismissed (1)" }).click();
  await page.getByRole("button", { name: `Bring back ${BLACK.name}` }).click();
  await page.getByRole("button", { name: "Dismissed (0)" }).click();
  const history = item.getByRole("list", { name: "Recent history" }).getByRole("listitem");
  await expect(history).toContainText(["Brought back", "Dismissed", `Ordered ${toBuy} spools`]);
});

test.describe("at a phone's width", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("step 61: the bottom bar replaces the side navigation, and Inventory and a spool's page fit", async ({
    page,
  }) => {
    await page.goto("/");
    await signIn(page, ADMIN, PASSWORD);
    await expect(page.getByRole("button", { name: new RegExp(BLACK.name) })).toBeVisible();

    await expect(page.getByRole("navigation", { name: "Main" })).toHaveCount(0);
    const bar = page.getByRole("navigation", { name: "App" });
    await expect(bar).toBeVisible();

    const fits = async (what: string) => {
      await expect(page.getByText("Loading…")).toHaveCount(0);
      const width = await page.evaluate(() => document.documentElement.scrollWidth);
      expect(width, what).toBeLessThanOrEqual(390);
    };
    await fits("Inventory");

    await bar.getByRole("button", { name: "Menu" }).click();
    await page.getByRole("dialog", { name: "Menu" }).getByRole("link", { name: "Spools" }).click();
    await page
      .getByRole("button", { name: new RegExp(`^${RED.name} #`) })
      .first()
      .click();
    await page.getByRole("link", { name: "View spool" }).click();
    await expect(page.getByRole("heading", { level: 1, name: RED.name })).toBeVisible();
    await expect(bar).toBeVisible();
    await fits("a spool's page");
  });
});
