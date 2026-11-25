// Comments on project documents on a phone (TCK-qg4r; the rest:
// doc-comments.spec.ts): select, write, read, resolve; the counts in the tree;
// a missing file's. TICKET_E2E_SHOTS=<dir> also writes screenshots.

import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { settle, useProject } from "./fixture.ts";
import { seedDocs, write } from "./docsFiles.ts";
import { selectInDocument } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await settle(page);
  await page.screenshot({ path: join(shots, `phone-${name}.png`) });
}

test.describe("comments on project documents, phone", () => {
  const p = useProject("DCP", (project) => {
    seedDocs(project);
    write(project, "docs/old.md", "# Old\n\nThe old words.\n");
  });

  test("write one, read and resolve it; the tree's counts; nothing is wider than the screen", async ({ page }) => {
    const fits = async (): Promise<void> => {
      expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    };
    const add = async (words: string, text: string): Promise<void> => {
      await selectInDocument(page, words);
      await page.getByTestId("comment-action").tap();
      await page.getByTestId("comment-composer-text").fill(text);
      await fits();
      await shot(page, `composer-${words.replaceAll(" ", "-")}`);
      await page.getByTestId("comment-composer-save").tap();
      await expect(page.getByTestId("comment-composer")).toHaveCount(0);
    };
    await page.goto(`${p.base}/DCP/docs/docs/old.md`);
    await add("old words", "Still true?");
    await page.goto(`${p.base}/DCP/docs/docs/guide.md`);
    await add("The guide", "To what?");
    await add("Paragraph 0", "More of these?");
    await page.getByTestId("threads-count").tap();
    const thread = page.getByTestId("comment-thread");
    await expect(thread.getByTestId("thread-text")).toHaveText("To what?");
    await expect(thread.getByTestId("thread-close")).toBeInViewport();
    await fits();
    await shot(page, "thread");
    await thread.getByTestId("thread-close").tap();
    await expect(thread.getByTestId("thread-reopen")).toBeVisible();
    await thread.getByTestId("thread-dismiss").tap();

    rmSync(join(p.dir, "docs/old.md"));
    await page.getByTestId("docs-back").tap();
    const tree = page.getByTestId("docs-tree");
    await tree.locator('[data-path="docs"][aria-expanded="false"]').tap();
    await expect(tree.locator('[data-path="docs/guide.md"]').getByTestId("docs-count-open")).toHaveText("1");
    const other = page.getByTestId("docs-others").locator('[data-path="docs/old.md"]');
    await expect(other).toContainText("missing", { timeout: 10_000 });
    await fits();
    await shot(page, "tree");
    await other.tap();
    await page.getByTestId("comment-row-open").tap();
    await expect(thread.getByTestId("thread-file-missing")).toBeVisible();
    await fits();
    await shot(page, "missing");
  });
});
