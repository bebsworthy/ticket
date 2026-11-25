// The project's documents on a phone (TCK-k59a; the rest: docs.spec.ts): the
// menu's entry, the tree as a page, a document with its way back.

import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { seedDocs } from "./docsFiles.ts";

test.describe("project documents, phone", () => {
  const p = useProject("DOM", seedDocs);

  test("menu, tree, document and back; nothing is wider than the screen", async ({ page }) => {
    const fits = async (): Promise<void> => {
      expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    };
    await page.goto(`${p.base}/DOM/board`);
    await page.getByTestId("nav-menu").tap();
    await page.getByTestId("nav-panel").getByTestId("nav-docs").tap();
    await expect(page).toHaveURL(`${p.base}/DOM/docs`);
    await expect(page.getByTestId("phone-page")).toHaveText("Docs");
    const tree = page.getByTestId("docs-tree");
    await tree.locator('[data-path="docs"]').tap();
    const row = tree.locator('[data-path="docs/guide.md"]');
    expect((await row.boundingBox())!.height).toBeGreaterThanOrEqual(40);
    await fits();
    await row.tap();
    const doc = page.getByTestId("docs-document");
    await expect(doc.locator("h1")).toHaveText("The guide");
    await expect(tree).toHaveCount(0);
    await fits();
    await doc.getByRole("link", { name: "decisions" }).tap();
    await expect(page.getByTestId("docs-folder")).toContainText("ADR 1: The first");
    await page.goBack();
    await expect(doc.locator("h1")).toHaveText("The guide");
    await page.getByTestId("docs-back").tap();
    await expect(page).toHaveURL(`${p.base}/DOM/docs`);
    // The folder is still open.
    await expect(row).toBeVisible();
  });
});
