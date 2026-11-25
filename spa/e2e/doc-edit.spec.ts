// Editing project documents in the web UI (TCK-pk5y) over real files and git:
// the bytes a save writes, comments around an edit, a file that changes while
// it is edited, two tabs, what cannot be edited. The phone: doc-edit.mobile.
// spec.ts; the states over jsdom: tests/docEdit.test.ts.
//
// TICKET_E2E_SHOTS=<dir> also writes screenshots, light and dark.

import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, readFileSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { hermeticEnv, settle, useProject } from "./fixture.ts";
import { seedDocs, write } from "./docsFiles.ts";
import { answerLeave, selectInDocument } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  for (const scheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await settle(page);
    await page.screenshot({ path: join(shots, `${name}-${scheme}.png`) });
  }
  await page.emulateMedia({ colorScheme: "light" });
}

const CRLF = "﻿---\r\nname: plan\r\n---\r\n\r\n# The plan\r\n\r\nFirst we measure.\r\nThen we cut.\r\n\r\nA closing line.";
const ROW = `| ${"a | ".repeat(90)}\n`;

test.describe.configure({ mode: "serial" });

test.describe("editing project documents", () => {
  const p = useProject("DED", (project) => {
    seedDocs(project);
    write(project, "AGENTS.md", "# Rules\n\nBe kind.\n");
    symlinkSync("AGENTS.md", join(project.dir, "CLAUDE.md"));
    write(project, "docs/plan.md", CRLF);
    write(project, "docs/wide.md", `# Wide\n\n| ${"h | ".repeat(90)}\n|${"---|".repeat(90)}\n${ROW.repeat(110)}`);
    write(project, "docs/locked.md", "# Locked\n\nAs it is.\n");
    chmodSync(join(project.dir, "docs/locked.md"), 0o444);
    execFileSync("git", ["add", "-A"], { cwd: project.dir, env: hermeticEnv(project.world) });
  });

  let errors: string[] = [];
  test.beforeEach(({ page }) => {
    errors = [];
    page.on("pageerror", (error) => errors.push(String(error)));
  });
  test.afterEach(() => expect(errors).toEqual([]));

  test.use({ viewport: { width: 1280, height: 800 } });

  const onDisk = (path: string): string => readFileSync(join(p.dir, path), "utf8");
  const doc = (page: Page) => page.getByTestId("docs-document");
  const source = (page: Page) => page.getByTestId("editor-source");
  const open = async (page: Page, path: string): Promise<void> => {
    await page.goto(`${p.base}/DED/docs/${path}`);
    await expect(page.getByTestId("editor-edit")).toBeVisible();
  };
  const edit = async (page: Page, path: string): Promise<void> => {
    await open(page, path);
    await page.getByTestId("editor-edit").click();
    await expect(source(page)).toBeFocused();
  };
  const save = async (page: Page): Promise<void> => {
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("docs-editor")).toHaveCount(0);
  };

  test("CRLF, a BOM, front matter and no final newline stay; comments follow", async ({ page }) => {
    await open(page, "docs/plan.md");
    for (const words of ["measure", "closing"]) {
      await selectInDocument(page, words);
      await page.getByTestId("comment-action").click();
      await page.getByTestId("comment-composer-text").fill(`About ${words}`);
      await page.getByTestId("comment-composer-save").click();
      await expect(doc(page).locator("mark.cmt-mark").filter({ hasText: words })).toBeVisible();
    }
    // The row above the document is as high as its button.
    expect((await doc(page).boundingBox())!.y).toBeLessThan(120);
    await shot(page, "read");
    await page.keyboard.press("Escape");
    await page.getByTestId("editor-edit").click();
    await expect(source(page)).toHaveValue(CRLF.slice(1).replaceAll("\r\n", "\n") + "\n");
    await expect(page.getByTestId("editor-preview").locator("mark.cmt-mark")).toHaveCount(2);
    await shot(page, "edit-clean");
    const text = await source(page).inputValue();
    await source(page).fill(text.replace("# The plan", "Above all.\n\n# The plan").replace("A closing line.\n", "The end.\n"));
    await expect(page.getByTestId("editor-preview")).toContainText("Above all.");
    await expect(page.getByTestId("editor-preview").locator("mark.cmt-mark")).toHaveCount(0);
    await shot(page, "edit-dirty");
    await page.keyboard.press("ControlOrMeta+s");
    await expect(page.getByTestId("docs-editor")).toHaveCount(0);
    await expect(page.getByTestId("docs-toast")).toHaveText("docs/plan.md: 10 → 12 lines");
    expect(onDisk("docs/plan.md")).toBe(
      CRLF.replace("# The plan", "Above all.\r\n\r\n# The plan").replace("A closing line.", "The end."),
    );
    // One went along with its text, the other lost it.
    await expect(doc(page).locator("mark.cmt-mark")).toHaveText([/^measure/]);
    await expect(doc(page).locator('[data-drifted="true"]')).toBeVisible();
    await shot(page, "saved");
  });

  test("a change on disk while editing: the notice; save over it, or reload", async ({ page }) => {
    await edit(page, "docs/guide.md");
    await source(page).pressSequentially("mine ");
    write(p, "docs/guide.md", "# Theirs\n");
    await expect(page.getByTestId("external-change")).toBeVisible({ timeout: 10_000 });
    await expect(source(page)).toHaveValue(/^---\nname: guide[^]*mine $/);
    await shot(page, "stale");
    await page.getByTestId("editor-reload").click();
    await expect(source(page)).toHaveValue("# Theirs\n");
    await expect(page.getByTestId("external-change")).toHaveCount(0);

    await source(page).fill("# Mine\n");
    write(p, "docs/guide.md", "# Theirs again\n");
    await page.getByTestId("editor-save").click(); // before the page knows
    await expect(page.getByTestId("docs-toast").first()).toHaveText(/changed elsewhere/);
    expect(onDisk("docs/guide.md")).toBe("# Theirs again\n");
    await save(page);
    expect(onDisk("docs/guide.md")).toBe("# Mine\n");
    await expect(doc(page).locator("h1")).toHaveText("Mine");
  });

  test("another tab shows a save by itself", async ({ page, context }) => {
    const other = await context.newPage();
    await other.goto(`${p.base}/DED/docs/docs/adr/0001.md`);
    await expect(doc(other).locator("h1")).toHaveText("ADR 1: The first");
    await edit(page, "docs/adr/0001.md");
    await source(page).fill("# ADR 1: Changed\n");
    await save(page);
    await expect(doc(other).locator("h1")).toHaveText("ADR 1: Changed", { timeout: 10_000 });
    await other.close();
  });

  test("leaving asks; the draft comes back, and is stale when the file moved on", async ({ page }) => {
    await edit(page, "docs/spec%20one.md");
    await source(page).fill("# Mine\n");
    const readme = page.getByTestId("docs-tree").locator('[data-path="README.md"]');
    await readme.click();
    await expect(page.getByTestId("leave-question")).toHaveText(
      "This document has unsaved edits — leave? (kept as a draft)",
    );
    await shot(page, "leave");
    await answerLeave(page, "stay");
    await expect(source(page)).toHaveValue("# Mine\n");
    await readme.click();
    await answerLeave(page, "leave");
    await expect(doc(page).locator("h1")).toHaveText("The project");
    write(p, "docs/spec one.md", "# Theirs\n");
    await page.goBack();
    await expect(source(page)).toHaveValue("# Mine\n");
    await expect(page.getByTestId("external-change")).toBeVisible({ timeout: 10_000 });
    await page.getByTestId("editor-done").click();
    await expect(page.getByTestId("leave-question")).toHaveText("This document has unsaved edits — leave the editor and lose them?");
    await answerLeave(page, "leave");
    await expect(doc(page).locator("h1")).toHaveText("Theirs");
  });

  test("a link is written through; what cannot be edited says why; a dense one has no preview", async ({ page }) => {
    await edit(page, "CLAUDE.md");
    await source(page).fill("# Rules\n\nBe brief.\n");
    await save(page);
    expect(onDisk("AGENTS.md")).toBe("# Rules\n\nBe brief.\n");
    expect(onDisk("CLAUDE.md")).toBe("# Rules\n\nBe brief.\n");

    await page.goto(`${p.base}/DED/docs/docs/locked.md`);
    await expect(page.getByTestId("docs-edit-refused")).toHaveText(/^Cannot be edited here: /);
    await expect(page.getByTestId("editor-edit")).toHaveCount(0);
    await shot(page, "refused");

    await edit(page, "docs/wide.md");
    await expect(page.getByTestId("editor-no-preview")).toBeVisible();
    await expect(page.getByTestId("editor-preview")).toHaveCount(0);
    await shot(page, "dense");
    const before = onDisk("docs/wide.md");
    await source(page).fill(before.replace("# Wide", "# Wider"));
    await save(page);
    expect(onDisk("docs/wide.md")).toBe(before.replace("# Wide", "# Wider"));

    const git = (...args: string[]): string =>
      execFileSync("git", args, { cwd: p.dir, env: hermeticEnv(p.world), encoding: "utf8" });
    expect(git("status", "--porcelain", "--untracked-files=all")).not.toContain(".tmp");
    expect(git("ls-files")).not.toContain(".tmp");
  });
});
