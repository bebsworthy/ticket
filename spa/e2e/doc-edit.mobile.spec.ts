// Editing a project document on a phone (TCK-pk5y; the rest: doc-edit.spec.
// ts): the actions below the source, as on a ticket; nothing wider than the
// screen. TICKET_E2E_SHOTS=<dir> also writes screenshots.

import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { settle, useProject } from "./fixture.ts";
import { seedDocs, write } from "./docsFiles.ts";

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

test.describe("editing a project document, phone", () => {
  const p = useProject("DEP", seedDocs);

  test("edit, a change on disk, save", async ({ page }) => {
    const fits = async (): Promise<void> => {
      expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    };
    await page.goto(`${p.base}/DEP/docs/docs/guide.md`);
    await expect(page.getByTestId("docs-document").locator("h1")).toBeVisible();
    await fits();
    await shot(page, "read");
    await page.getByTestId("editor-edit").tap();
    const source = page.getByTestId("editor-source");
    const text = await source.inputValue();
    await source.fill(text.replace("# The guide", "# The handbook"));
    await expect(page.getByTestId("editor-save")).toBeInViewport();
    await fits();
    await shot(page, "edit");
    await page.getByTestId("editor-preview").scrollIntoViewIfNeeded();
    await expect(page.getByTestId("editor-save")).toBeInViewport();
    write(p, "docs/guide.md", `${text}\nOne more.\n`);
    await expect(page.getByTestId("external-change")).toBeAttached({ timeout: 10_000 });
    await page.getByTestId("external-change").scrollIntoViewIfNeeded();
    await fits();
    await shot(page, "stale");
    await page.getByTestId("editor-save").tap();
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("The handbook");
    expect(readFileSync(join(p.dir, "docs/guide.md"), "utf8")).toBe(text.replace("# The guide", "# The handbook"));
    await fits();
    await shot(page, "saved");
  });
});
