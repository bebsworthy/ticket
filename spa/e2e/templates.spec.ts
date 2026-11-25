// Ticket templates e2e (TCK-e97g) — MUTATING, so it runs against a SPAWNED
// `ticket serve` on a HERMETIC temp project (`useProject`).
//
// Covers: the composer's Template select (fields it fills, a field of one's
// own over it, description and spec of the created ticket), the skeleton that
// counts as no spec once the card is in todo, the guidance comments the
// ticket page hides and the editor shows, the palette's `New <title>`, a
// template changed on disk, and a project without any. Set
// TICKET_E2E_SHOTS=<dir> to also save review screenshots.

import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { devices, expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { card, column, dragTo } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";

test.describe.configure({ mode: "serial" });

async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

test.describe("ticket templates (spawned server, hermetic project)", () => {
  const p = useProject("TPL", () => {
    writeFileSync(
      template("chore.md"),
      "---\ntitle: Chore\nstatus: idea\ntheme: web-ui\nrelease: 3\n---\n## What\n\n<!-- One sentence. -->\n",
    );
    writeFileSync(template("broken.md"), "---\nowner: me\n---\n");
  });
  const { cli } = p;
  const template = (file: string): string => join(p.dir, "docs/tasks/_templates", file);

  const created = async (page: Page, title: string) => {
    const made = page.locator("[data-id]").filter({ hasText: title }).first();
    await expect(made).toBeVisible();
    return (await made.getAttribute("data-id"))!;
  };

  test("pick, override the theme, create: description and spec are there", async ({ page }) => {
    await page.goto(`${p.base}/TPL`);
    await page.getByTestId("nav-new-ticket").click();
    const select = page.getByTestId("composer-template");
    await expect(select.locator("option")).toHaveText(["— none —", "Bug report", "Chore", "Feature", "Spike"]);
    await select.selectOption("chore");
    await expect(page.getByTestId("composer-status")).toHaveValue("idea");
    await expect(page.getByTestId("composer-theme")).toHaveValue("web-ui");
    await expect(page.getByTestId("composer-release")).toHaveValue("3");
    await shot(page, "composer-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "composer-dark");
    // Another template, a field of one's own over it.
    await select.selectOption("bug");
    await expect(page.getByTestId("composer-status")).toHaveValue("backlog");
    await expect(page.getByTestId("composer-theme")).toHaveValue("");
    await page.getByTestId("composer-theme").selectOption("cli");
    await page.getByTestId("composer-title").fill("Crash on empty input");
    await page.keyboard.press("Enter");
    const id = await created(page, "Crash on empty input");
    await expect(column(page, "backlog").locator(`[data-id="${id}"]`)).toBeVisible();
    const shown = cli(["task", id]);
    expect(shown).toContain("cli");
    expect(shown).toContain("## Done when");
    expect(shown).toContain("<!--");
    expect(cli(["task", id, "spec", "get"])).toContain("## Cause");
  });

  test("an untouched skeleton is no spec: the card in todo says so, a written one does not", async ({ page }) => {
    await page.goto(`${p.base}/TPL`);
    const id = await created(page, "Crash on empty input");
    const badge = card(page, id).getByTestId("card-no-spec");
    await expect(badge).toHaveCount(0);
    await dragTo(page, card(page, id), column(page, "todo"));
    await expect(badge).toBeVisible();
    await expect(page.getByTestId("board-toast").filter({ hasText: "No spec yet" })).toBeVisible();
    await shot(page, "board-no-spec");
    cli(["task", id, "spec", "set"], { input: "## Cause\n\n<!-- guidance -->\n\nAn unchecked index.\n" });
    await expect(badge).toHaveCount(0, { timeout: 5000 });
  });

  test("the ticket page hides the guidance, the editor shows it", async ({ page }) => {
    await page.goto(`${p.base}/TPL`);
    const id = await created(page, "Crash on empty input");
    await page.goto(`${p.base}/TPL/t/${id}`);
    await expect(page.getByRole("heading", { name: "Done when" })).toBeVisible();
    expect(await page.locator("main").innerText()).not.toContain("<!--"); // the text one sees
    await shot(page, "ticket-light");
    await page.getByTestId("editor-edit").first().click();
    await expect(page.getByTestId("editor-source").first()).toHaveValue(/<!-- /);
  });

  test("the palette opens the composer on a template; a lane wins over its status", async ({ page }) => {
    await page.goto(`${p.base}/TPL`);
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByTestId("palette-input").fill("New ");
    await expect(page.getByTestId("command-palette")).toContainText("New Bug report");
    await shot(page, "palette-light");
    await page.getByTestId("palette-input").fill("New Chore");
    await expect(page.getByTestId("command-palette")).toContainText("New Chore");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("composer-template")).toHaveValue("chore");
    await expect(page.getByTestId("composer-status")).toHaveValue("idea");
    await page.getByTestId("composer-cancel").click();
    await column(page, "doing").getByTestId("column-new").click();
    await page.getByTestId("composer-template").selectOption("chore");
    await expect(page.getByTestId("composer-status")).toHaveValue("doing");
    await expect(page.getByTestId("composer-theme")).toHaveValue("web-ui");
  });

  test("phone: the composer fits", async ({ browser }) => {
    const { defaultBrowserType: _, ...phone } = devices["iPhone 13"];
    const context = await browser.newContext(phone);
    const page = await context.newPage();
    await page.goto(`${p.base}/TPL/board`);
    await page.getByTestId("nav-new-ticket").click();
    await page.getByTestId("composer-template").selectOption("chore");
    await expect(page.getByTestId("composer-status")).toHaveValue("idea");
    const box = (await page.getByTestId("composer-template").boundingBox())!;
    const width = page.viewportSize()!.width;
    expect(box.x + box.width).toBeLessThanOrEqual(width);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await shot(page, "composer-phone");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "composer-phone-dark");
    await context.close();
  });

  test("the list is read when the composer opens; without templates there is no select", async ({ page }) => {
    await page.goto(`${p.base}/TPL`);
    writeFileSync(template("bug.md"), "---\ntitle: Defect\n---\nEdited.\n");
    await page.getByTestId("nav-new-ticket").click();
    await expect(page.getByTestId("composer-template").locator("option")).toContainText(["Defect"]);
    await page.getByTestId("composer-cancel").click();
    rmSync(template(""), { recursive: true });
    const listed = page.waitForResponse((res) => res.url().endsWith("/templates"));
    await page.getByTestId("nav-new-ticket").click();
    await listed;
    await expect(page.getByTestId("composer-title")).toBeVisible();
    await expect(page.getByTestId("composer-template")).toHaveCount(0);
  });
});
