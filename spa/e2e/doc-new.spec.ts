// Creating a project document in the web UI (TCK-xrwq) over real files and
// git: what a save writes, what is refused and that nothing is left by it,
// the draft. The phone: doc-new.mobile.spec.ts; the states over jsdom:
// tests/docNew.test.ts.
//
// TICKET_E2E_SHOTS=<dir> also writes screenshots, light and dark.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, symlinkSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { hermeticEnv, settle, useProject } from "./fixture.ts";
import { seedDocs, write } from "./docsFiles.ts";
import { answerLeave } from "./helpers.ts";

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

test.describe.configure({ mode: "serial" });

test.describe("creating project documents", () => {
  const p = useProject("DNW", (project) => {
    seedDocs(project);
    mkdirSync(join(project.world, "outside"));
    symlinkSync(join(project.world, "outside"), join(project.dir, "docs/away"));
    const git = (...args: string[]): void => {
      execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.com", ...args], {
        cwd: project.dir,
        env: hermeticEnv(project.world),
      });
    };
    git("add", "-A");
    git("commit", "-qm", "start");
  });

  let errors: string[] = [];
  test.beforeEach(({ page }) => {
    errors = [];
    page.on("pageerror", (error) => errors.push(String(error)));
  });
  test.afterEach(() => expect(errors).toEqual([]));

  test.use({ viewport: { width: 1280, height: 800 } });

  const changes = (): string[] =>
    execFileSync("git", ["status", "--porcelain", "-uall"], { cwd: p.dir, env: hermeticEnv(p.world), encoding: "utf8" })
      .split("\n")
      .filter((line) => line !== "" && !line.includes("docs/tasks/"));
  const source = (page: Page) => page.getByTestId("editor-source");
  const name = (page: Page) => page.getByTestId("docs-new-name");
  const folder = (page: Page) => page.getByTestId("docs-new-folder");
  const told = (page: Page) => page.getByTestId("docs-new-path");
  const save = (page: Page) => page.getByTestId("editor-save");

  test("from a folder's page: named, written, saved; nothing on disk before", async ({ page }) => {
    await page.goto(`${p.base}/DNW/docs/docs`);
    await expect(page.getByTestId("docs-new-here")).toBeVisible();
    await shot(page, "folder");
    await page.getByTestId("docs-new-here").click();
    await expect(name(page)).toBeFocused();
    await expect(folder(page)).toHaveValue("docs");
    await shot(page, "empty");
    await folder(page).fill("docs/plans/2026");
    await name(page).fill("the plan");
    await expect(told(page)).toContainText("docs/plans/2026/the plan.md");
    await name(page).press("Enter");
    await expect(source(page)).toBeFocused();
    await source(page).fill("# The plan\n\nSee [the guide](../../guide.md).\n");
    await expect(page.getByTestId("editor-preview").locator("h1")).toHaveText("The plan");
    await shot(page, "written");
    expect(changes()).toEqual([]);
    await page.keyboard.press("ControlOrMeta+s");
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("The plan");
    await expect(page).toHaveURL(`${p.base}/DNW/docs/docs/plans/2026/the%20plan.md`);
    await expect(page.getByTestId("docs-tree").locator('[data-path="docs/plans/2026/the plan.md"]')).toBeVisible();
    await expect(page.getByTestId("docs-toast")).toHaveText("docs/plans/2026/the plan.md: created, 3 lines");
    await shot(page, "created");
    expect(changes()).toEqual(['?? "docs/plans/2026/the plan.md"']);
    expect(readdirSync(join(p.dir, "docs/plans/2026"))).toEqual(["the plan.md"]);
    expect(readFileSync(join(p.dir, "docs/plans/2026/the plan.md"), "utf8")).toBe(
      "# The plan\n\nSee [the guide](../../guide.md).\n",
    );
    // A document as any other: its link works, and it is edited.
    await page.getByTestId("docs-document").getByRole("link", { name: "the guide" }).click();
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("The guide");
    await page.goBack();
    await page.getByTestId("editor-edit").click();
    await source(page).fill("# The better plan\n");
    await save(page).click();
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("The better plan");
  });

  test("a file an agent follows, from the palette", async ({ page }) => {
    await page.goto(`${p.base}/DNW/board`);
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByTestId("palette-input").fill("new document");
    await page.keyboard.press("Enter");
    await expect(folder(page)).toHaveValue("");
    await name(page).fill("AGENTS");
    await source(page).fill("# Rules\n");
    await save(page).click();
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("Rules");
    expect(changes()).toContain("?? AGENTS.md");
  });

  test("what is refused says why, keeps the draft and leaves nothing", async ({ page }) => {
    const before = changes();
    await page.goto(`${p.base}/DNW/docs/README.md`);
    await page.getByTestId("docs-add").click();
    await source(page).fill("# Mine\n");
    // Told by the page.
    for (const [at, called, why] of [
      ["", "README", "There is a document with that name."],
      ["docs/tasks", "x", "The tickets' folder"],
      ["../outside", "x", "not a path inside the project"],
    ]) {
      await folder(page).fill(at!);
      await name(page).fill(called!);
      await expect(told(page)).toContainText(why!);
      await expect(save(page)).toBeDisabled();
    }
    await shot(page, "refused");
    // Told by the server. One that is there and one that is not say the same.
    for (const [at, called, why] of [
      ["", "secret", "git ignores it"],
      ["new", "secret", "git ignores it"],
      ["seeds", "two", "exclude"],
      ["docs/away", "x", "link"],
      ["docs/guide.md", "x", "docs/guide.md"],
    ]) {
      await folder(page).fill(at!);
      await name(page).fill(called!);
      await expect(told(page).locator("code")).toBeVisible();
      await save(page).click();
      await expect(told(page)).toContainText(why!);
      await expect(told(page)).toHaveClass(/refused/);
      await expect(name(page)).toBeFocused();
    }
    expect(changes()).toEqual(before);
    for (const made of ["new", "seeds/two.md"]) expect(existsSync(join(p.dir, made)), made).toBe(false);
    expect(readdirSync(join(p.world, "outside"))).toEqual([]);
    expect(readFileSync(join(p.dir, "secret.md"), "utf8")).toBe("# Secret\n");
    await expect(source(page)).toHaveValue("# Mine\n");
  });

  test("someone made it meanwhile: the draft stays, another name is free", async ({ page }) => {
    await page.goto(`${p.base}/DNW/docs/docs?new`);
    await source(page).fill("# Mine\n");
    await name(page).fill("notes");
    write(p, "docs/notes.md", "# Theirs\n");
    await save(page).click(); // before the page knows
    await expect(page.getByTestId("docs-toast")).toHaveText(/not created — draft kept/);
    await expect(told(page)).toContainText("docs/notes.md exists already");
    await shot(page, "taken");
    expect(readFileSync(join(p.dir, "docs/notes.md"), "utf8")).toBe("# Theirs\n");
    await expect(name(page)).toBeFocused();
    await name(page).fill("notes-2");
    await save(page).click();
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("Mine");
    expect(readFileSync(join(p.dir, "docs/notes-2.md"), "utf8")).toBe("# Mine\n");
    // Back does not return to the form.
    await page.goto(`${p.base}/DNW/docs/README.md`);
    await page.goBack();
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("Mine");
    await expect(page.getByTestId("docs-new")).toHaveCount(0);
  });

  test("leaving asks; the draft is there on return, after a reload too", async ({ page }) => {
    await page.goto(`${p.base}/DNW/docs/docs/adr`);
    await page.getByTestId("docs-new-here").click();
    await name(page).fill("0002");
    await source(page).fill("# ADR 2\n");
    await page.getByTestId("docs-tree").locator('[data-path="README.md"]').click();
    await answerLeave(page, "stay", "This document is not created yet — leave? (kept as a draft)");
    await expect(source(page)).toHaveValue("# ADR 2\n");
    await page.getByTestId("docs-tree").locator('[data-path="README.md"]').click();
    await answerLeave(page, "leave");
    await expect(page.getByTestId("docs-document").locator("h1")).toHaveText("The project");
    await page.reload();
    await page.getByTestId("docs-add").click();
    await expect(source(page)).toHaveValue("# ADR 2\n");
    await expect(folder(page)).toHaveValue("docs/adr");
    await expect(name(page)).toHaveValue("0002");
    await expect(page.getByTestId("docs-new-kept")).toBeVisible();
    await shot(page, "kept");
    await page.getByTestId("editor-done").click();
    await answerLeave(page, "leave", "This document is not created yet — leave the editor and lose it?");
    await expect(page.getByTestId("docs-new")).toHaveCount(0);
    expect(existsSync(join(p.dir, "docs/adr/0002.md"))).toBe(false);
    await page.getByTestId("docs-add").click();
    await expect(source(page)).toHaveValue("");
  });

  test("a narrow window", async ({ page }) => {
    await page.setViewportSize({ width: 820, height: 700 });
    await page.goto(`${p.base}/DNW/docs/docs?new`);
    await name(page).fill("x");
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    await shot(page, "narrow");
  });
});
