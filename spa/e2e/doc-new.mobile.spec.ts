// Creating a project document on a phone (TCK-xrwq; the rest: doc-new.spec.
// ts): the tree's entry, the form above the text, nothing wider than the
// screen. TICKET_E2E_SHOTS=<dir> also writes screenshots.

import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { settle, useProject } from "./fixture.ts";
import { seedDocs } from "./docsFiles.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await settle(page);
    await page.screenshot({ path: join(shots, `phone-${name}-${scheme}.png`) });
  }
  await page.emulateMedia({ colorScheme: "light" });
}

test.describe("creating a project document, phone", () => {
  const p = useProject("DNP", seedDocs);

  test("from the tree and from a folder", async ({ page }) => {
    const fits = async (): Promise<void> => {
      expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    };
    await page.goto(`${p.base}/DNP/docs`);
    const add = page.getByTestId("docs-add");
    const box = (await add.boundingBox())!;
    expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(40);
    await fits();
    await shot(page, "tree");
    await add.tap();
    await expect(page.getByTestId("docs-new-folder")).toHaveValue("");
    await expect(page.getByTestId("docs-tree")).toHaveCount(0);
    await fits();
    // The way back, with nothing written.
    await page.getByTestId("docs-back").tap();
    await expect(page.getByTestId("docs-tree")).toBeVisible();

    await page.goto(`${p.base}/DNP/docs/docs`);
    await fits();
    await shot(page, "folder");
    await page.getByTestId("docs-new-here").tap();
    await page.getByTestId("docs-new-name").fill("a-name-that-is-rather-long-and-goes-on-and-on-until-it-no-longer-fits");
    await page.getByTestId("editor-source").fill("# On the train\n");
    await expect(page.getByTestId("editor-save")).toBeInViewport();
    await fits();
    await page.evaluate(() => scrollTo(0, 0));
    await shot(page, "new");
    await page.getByTestId("docs-new-folder").fill("docs/tasks");
    await expect(page.getByTestId("docs-new-path")).toHaveClass(/refused/);
    await fits();
    await shot(page, "refused");
    await page.getByTestId("docs-new-folder").fill("docs");
    await page.getByTestId("docs-new-name").fill("train");
    await page.getByTestId("editor-save").tap();
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("On the train");
    expect(readFileSync(join(p.dir, "docs/train.md"), "utf8")).toBe("# On the train\n");
    await fits();
    await shot(page, "created");
  });
});
