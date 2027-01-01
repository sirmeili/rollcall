// The stock pages against the real server and the seeded stock in e2e/seed.sql:
// Black PLA (spool 1 sealed, spool 2 open at 12%), Dark Gray PETG (spool 3 sealed) and
// White PLA (spool 4 open at 0%). Spools 2 and 4 are in the seeded printer's AMS.

import { expect, test } from "@playwright/test";
import { failOnBrowserErrors, signInAt } from "./helpers.ts";

failOnBrowserErrors();

test("viewers see inventory and spools without edit controls", async ({ page }) => {
  await signInAt(page, "/", "e2e-viewer");

  await expect(page.getByRole("heading", { name: "Black PLA Basic" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Nearly out 2" })).toBeVisible();
  await expect(page.getByText("LOW", { exact: true })).toBeVisible();
  await expect(page.getByRole("link", { name: "Open spool, 12 percent left" })).toBeVisible();

  await page.getByRole("button", { name: "List" }).click();
  await expect(page.getByRole("table")).toContainText("Dark Gray PETG HF");

  // Search and the filter sheet.
  await page.getByRole("searchbox", { name: "Search name or color" }).fill("gray");
  await expect(page.getByRole("table")).not.toContainText("Black PLA Basic");
  await page.getByRole("searchbox", { name: "Search name or color" }).fill("");
  await page.getByRole("button", { name: "Filter" }).click();
  const sheet = page.getByRole("dialog", { name: "Filter" });
  await sheet.getByRole("button", { name: /^PETG/ }).click();
  await sheet.getByRole("button", { name: "Show 1 product" }).click();
  await expect(page.getByRole("table")).not.toContainText("Black PLA Basic");
  await expect(page.getByRole("button", { name: "PETG", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Clear", exact: true }).click();
  await expect(page.getByRole("table")).toContainText("Black PLA Basic");

  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Spools" })
    .click();
  // Other test files may add spools, so the total is not fixed.
  await expect(page.getByText(/^Showing 1–\d+ of \d+$/)).toBeVisible();
  await expect(page.getByRole("checkbox")).toHaveCount(0);

  await page.getByRole("link", { name: /Black PLA Basic #2/ }).click();
  await expect(page.getByText("12%", { exact: true })).toBeVisible();
  await expect(page.getByText("Loaded in AMS 1, slot 1 on E2E P1S")).toBeVisible();
  await expect(page.getByRole("button", { name: /Mark|Undo|Save/ })).toHaveCount(0);
});

test("editors record an action on a spool and undo it", async ({ page }) => {
  await signInAt(page, "/spools/3", "e2e-editor");
  await expect(page.getByText("Sealed", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "Mark opened" }).click();
  await expect(page.getByRole("status")).toHaveText("Recorded.");
  await expect(page.getByText("Open", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: /^Undo Opened/ }).click();
  await expect(page.getByText("Undid “Opened”.")).toBeVisible();
  await expect(page.getByText("Sealed", { exact: true })).toBeVisible();
});

test("editors move spools and edit notes", async ({ page }) => {
  await signInAt(page, "/spools", "e2e-editor");

  await page.getByRole("checkbox", { name: "Select spool 1" }).check();
  await page.getByRole("checkbox", { name: "Select spool 3" }).check();
  await page.getByLabel("Move to").fill("Dry box");
  await page.getByRole("button", { name: "Move", exact: true }).click();
  await expect(page.getByRole("status")).toHaveText("Moved 2 to Dry box.");
  await expect(page.getByRole("cell", { name: "Dry box" })).toHaveCount(2);

  await page.getByRole("link", { name: /Dark Gray PETG HF #3/ }).click();
  await page.getByLabel("Notes", { exact: true }).fill("Dried 8 h at 65 °C");
  await page.getByRole("button", { name: "Save notes" }).click();
  await expect(page.getByText("Saved")).toBeVisible();
  await page.reload();
  await expect(page.getByLabel("Notes", { exact: true })).toHaveValue("Dried 8 h at 65 °C");
});

test("Spools' filters and search survive Back, and a fresh visit starts at the defaults", async ({
  page,
}) => {
  await signInAt(page, "/spools", "e2e-viewer");
  const search = page.getByRole("searchbox", { name: "Search spools" });
  const white = page.getByRole("link", { name: /White PLA Basic #4/ });
  const black = page.getByRole("link", { name: /Black PLA Basic #2/ });
  await expect(black).toBeVisible();

  await page.getByRole("button", { name: "Open", exact: true }).click();
  await page.getByLabel("Type").selectOption("PLA");
  await search.fill("white");
  await expect(black).toHaveCount(0);
  await expect(white).toBeVisible();

  await white.click();
  await expect(page).toHaveURL(/\/spools\/4$/);
  await page.goBack();
  await expect(page).toHaveURL(/\/spools$/);
  await expect(search).toHaveValue("white");
  await expect(page.getByRole("button", { name: "Open", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(page.getByLabel("Type")).toHaveValue("PLA");
  await expect(white).toBeVisible();
  await expect(black).toHaveCount(0);
  await expect(page.getByText("Showing 1–1 of 1")).toBeVisible();

  const nav = page.getByRole("navigation", { name: "Main" });
  await nav.getByRole("link", { name: "Inventory" }).click();
  await nav.getByRole("link", { name: "Spools" }).click();
  await expect(search).toHaveValue("");
  await expect(page.getByRole("button", { name: "All", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(page.getByLabel("Type")).toHaveValue("All");
  await expect(black).toBeVisible();
});

test("a reload of Spools starts at the defaults, and Back after a reload elsewhere still restores", async ({
  page,
}) => {
  await signInAt(page, "/spools", "e2e-viewer");
  const search = page.getByRole("searchbox", { name: "Search spools" });
  const all = page.getByRole("button", { name: "All", exact: true });
  const open = page.getByRole("button", { name: "Open", exact: true });
  const white = page.getByRole("link", { name: /White PLA Basic #4/ });
  const black = page.getByRole("link", { name: /Black PLA Basic #2/ });
  await expect(black).toBeVisible();

  await open.click();
  await page.getByLabel("Type").selectOption("PLA");
  await search.fill("white");
  await expect(black).toHaveCount(0);
  await page.reload();
  await expect(search).toHaveValue("");
  await expect(all).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByLabel("Type")).toHaveValue("All");
  await expect(black).toBeVisible();

  // Reloaded on a spool, then Back in the same document: the filters come back.
  await open.click();
  await search.fill("white");
  await expect(black).toHaveCount(0);
  await white.click();
  await expect(page).toHaveURL(/\/spools\/4$/);
  await page.reload();
  await expect(page.getByRole("heading", { name: /White PLA Basic/ })).toBeVisible();
  await page.goBack();
  await expect(page).toHaveURL(/\/spools$/);
  await expect(search).toHaveValue("white");
  await expect(open).toHaveAttribute("aria-pressed", "true");
  await expect(white).toBeVisible();
  await expect(black).toHaveCount(0);

  // Inventory's "View spools" address: a reload starts at its search, not the one typed.
  await page.goto("/spools?q=black");
  await expect(search).toHaveValue("black");
  await search.fill("white");
  await expect(white).toBeVisible();
  await page.reload();
  await expect(search).toHaveValue("black");
  await expect(black).toBeVisible();
  await expect(white).toHaveCount(0);
});

test("editors change a product's settings", async ({ page }) => {
  await signInAt(page, "/products", "e2e-editor");

  await page.getByRole("button", { name: /^Dark Gray PETG HF/ }).click();
  const nearlyOut = page.getByLabel("Nearly-out % for Dark Gray PETG HF");
  await nearlyOut.fill("20");
  await nearlyOut.press("Tab");

  const item = page.getByRole("listitem").filter({ has: nearlyOut });
  await expect(item.getByRole("status")).toHaveText("Saved");
  await page.reload();
  await page.getByRole("button", { name: /^Dark Gray PETG HF/ }).click();
  await expect(page.getByLabel("Nearly-out % for Dark Gray PETG HF")).toHaveValue("20");
});

for (const width of [768, 1280]) {
  test(`Products fits a ${width}px wide window, with a row expanded`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await signInAt(page, "/products", "e2e-editor");

    const list = page.getByRole("list", { name: "Products" });
    await page.getByRole("button", { name: /^Dark Gray PETG HF/ }).click();
    await expect(page.getByLabel("Nearly-out % for Dark Gray PETG HF")).toBeVisible();

    const scrollWidth = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(scrollWidth).toBeLessThanOrEqual(width);
    // The list takes the page's full content width, as Inventory and Spools do.
    const listBox = await list.boundingBox();
    const pageBox = await page.locator("main .page").boundingBox();
    expect(listBox!.width).toBeCloseTo(pageBox!.width, 0);
  });

  for (const [role, who] of [
    ["editor", "an Editor"],
    ["viewer", "a Viewer"],
  ] as const) {
    test(`Products lays out an expanded row's five values for a ${width}px wide window, for ${who}`, async ({
      page,
    }) => {
      await page.setViewportSize({ width, height: 900 });
      await signInAt(page, "/products", `e2e-${role}`);

      const header = page.getByRole("button", { name: /^Dark Gray PETG HF/ });
      await header.click();
      const detail = page.locator(`#${await header.getAttribute("aria-controls")}`);
      // An Editor's fields are labelled inputs; a Viewer's values are terms of a list.
      const fields = [
        "Display name",
        "Low-stock threshold",
        "Nearly-out %",
        "Almost-gone %",
        /^Default price/,
      ].map((term) => detail.locator("label, dt").filter({ hasText: term }).locator(".."));
      const boxes = await Promise.all(fields.map(async (field) => (await field.boundingBox())!));

      const tops = new Set(boxes.map((box) => Math.round(box.y)));
      // On one line at a desktop's width, and on two at a tablet's.
      expect(tops.size).toBe(width === 1280 ? 1 : 2);
      const [name, ...numbers] = boxes;
      if (width === 1280) {
        for (const box of numbers) expect(name.width).toBeGreaterThan(box.width);
      }

      // Nothing is cut off: no field's content spills over into the next, nothing in the
      // expanded row lies outside it, and nothing in it clips its content.
      for (const field of fields) {
        expect(await field.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(
          0,
        );
      }
      const cut = await detail.evaluate((root) => {
        const outer = root.getBoundingClientRect();
        return [...root.querySelectorAll("*")]
          .filter((el) => {
            const box = el.getBoundingClientRect();
            if (box.width === 0 && box.height === 0) return false;
            const clips = getComputedStyle(el).overflowX !== "visible";
            return (
              box.left < outer.left - 0.5 ||
              box.right > outer.right + 0.5 ||
              (clips && el.scrollWidth > el.clientWidth)
            );
          })
          .map((el) => el.outerHTML.slice(0, 80));
      });
      expect(cut).toEqual([]);
    });
  }
}

test("the theme choice on Account is remembered", async ({ page }) => {
  await signInAt(page, "/account", "e2e-viewer");
  const appearance = page.getByRole("group", { name: "Appearance" });

  await appearance.getByRole("button", { name: "Dark" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");

  await page.goto("/account");
  await appearance.getByRole("button", { name: "Light" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
});
