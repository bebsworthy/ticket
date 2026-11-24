// Reasons on a status change e2e (TCK-s19b) — MUTATING, so it runs against
// a SPAWNED `ticket serve` on a HERMETIC temp project (`useProject`).
//
// Covers: Add reason on the board's warning toast (the note lands on the
// ticket and in the Timeline), the open form outliving the toast's timer,
// Esc, a ticket that moved meanwhile; the detail page's toast and its
// reason line; a reason written by the CLI showing up live; a phone's
// width. Set TICKET_E2E_SHOTS=<dir> to also save review screenshots.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { devices, expect, test, type Page } from "@playwright/test";
import { settle, useProject } from "./fixture.ts";
import { card, column, dragTo } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";

test.describe.configure({ mode: "serial" });

async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

test.describe("reasons on a status change (spawned server, hermetic project)", () => {
  const p = useProject("RSN", () => {
    cli(["task", "new", "Schema first", "--theme", "core"]); // RSN-0001
    cli(["task", "new", "Needs the schema"]); // RSN-0002
    cli(["task", "new", "No spec"]); // RSN-0003
    cli(["task", "new", "Also needs the schema"]); // RSN-0004
    cli(["task", r("RSN-0002"), "link", "add", "blocked-by", r("RSN-0001")]);
    cli(["task", r("RSN-0004"), "link", "add", "blocked-by", r("RSN-0001")]);
  });
  const { cli, r } = p;

  const toast = (page: Page, text: string) =>
    page
      .locator('[data-testid="board-toast"], [data-testid="editor-toast"]')
      .filter({ hasText: r(text) })
      .last();

  test("board: Add reason notes the move; the Timeline says why", async ({ page }) => {
    await page.goto(`${p.base}/RSN`);
    await dragTo(page, card(page, r("RSN-0002")), column(page, "doing"));
    const said = toast(page, "Blocked by RSN-0001.");
    await expect(said.getByTestId("toast-reason")).toBeVisible();
    await shot(page, "board-toast-light");
    await said.getByTestId("toast-reason").click();
    await expect(said.getByTestId("toast-reason-input")).toBeFocused();
    await expect(said.getByRole("button", { name: "Save reason" })).toBeDisabled();
    await page.keyboard.type("Hotfix, approved by Dana");
    await shot(page, "board-form-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "board-form-dark");
    await page.keyboard.press("Enter");
    await expect(toast(page, "reason added to RSN-0002")).toBeVisible();
    await expect(said).toHaveCount(0);
    expect(cli(["task", r("RSN-0002")])).toContain("reason: Hotfix, approved by Dana");
    await page.goto(`${p.base}/RSN/timeline`);
    await expect(page.locator('[title*="Reason: Hotfix, approved by Dana"]')).toHaveCount(1);
  });

  test("the open form outlives the toast's timer; Esc closes it", async ({ page }) => {
    await page.clock.install();
    await page.goto(`${p.base}/RSN`);
    await dragTo(page, card(page, r("RSN-0004")), column(page, "doing"));
    const said = toast(page, "Blocked by RSN-0001.");
    await said.getByTestId("toast-reason").click();
    await page.clock.fastForward(20_000);
    await expect(said.getByTestId("toast-reason-input")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(said).toHaveCount(0);
    expect(cli(["task", r("RSN-0004")])).not.toContain("reason:");
    cli(["task", r("RSN-0004"), "move", "backlog"]);
  });

  test("a ticket that moved meanwhile takes no reason, and the form says so", async ({ page }) => {
    await page.goto(`${p.base}/RSN`);
    await dragTo(page, card(page, r("RSN-0004")), column(page, "doing"));
    const said = toast(page, "Blocked by RSN-0001.");
    await said.getByTestId("toast-reason").click();
    cli(["task", r("RSN-0004"), "move", "backlog"]);
    await said.getByTestId("toast-reason-input").fill("too late");
    await page.keyboard.press("Enter");
    await expect(said.getByRole("alert")).toHaveText(r("RSN-0004 has moved since. No reason added."));
    expect(cli(["task", r("RSN-0004")])).not.toContain("reason:");
  });

  test("detail: Add reason, and the reason under the title; the CLI's shows up live", async ({ page }) => {
    await page.goto(r(`${p.base}/RSN/t/RSN-0003`));
    await expect(page.getByTestId("status-reason")).toHaveCount(0);
    await page.getByTestId("header-status").selectOption("todo");
    const said = toast(page, "No spec yet.");
    await said.getByTestId("toast-reason").click();
    await shot(page, "detail-form-light");
    await page.keyboard.type("<b>Quick</b> one");
    await said.getByRole("button", { name: "Save reason" }).click();
    const reason = page.getByTestId("status-reason");
    await expect(reason).toContainText("Reason: <b>Quick</b> one");
    // Past the watcher's tick: the page's own write and this one would be
    // one delta to it, which the page's own event covers.
    await page.waitForTimeout(600);
    cli(["task", r("RSN-0003"), "move", "todo", "--reason", "Ada agreed"], {
      env: { TICKET_ACTOR: "ada" },
    });
    await expect(reason).toHaveCount(2, { timeout: 5000 });
    await expect(reason.last()).toContainText("Reason: Ada agreed");
    await expect(reason.last()).toContainText("ada");
    await shot(page, "detail-reason-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "detail-reason-dark");
    // It is about the change: gone with the status.
    await page.getByTestId("header-status").selectOption("backlog");
    await expect(reason).toHaveCount(0);
  });

  test("Esc in the peek's form closes the form, not the peek", async ({ page }) => {
    await page.goto(r(`${p.base}/RSN?peek=RSN-0003`));
    const peek = page.getByTestId("peek");
    await peek.getByTestId("header-status").selectOption("todo");
    const said = toast(page, "No spec yet.");
    await said.getByTestId("toast-reason").click();
    await page.keyboard.press("Escape");
    await expect(said).toHaveCount(0);
    await expect(peek).toBeVisible();
    await expect(page).toHaveURL(/peek=/);
  });

  test("phone: the open form and the reason fit", async ({ browser }) => {
    const { defaultBrowserType: _, ...phone } = devices["iPhone 13"];
    const context = await browser.newContext(phone);
    const page = await context.newPage();
    await page.goto(`${p.base}/RSN/list`);
    const menu = card(page, r("RSN-0004")).getByTestId("card-menu-button");
    await menu.scrollIntoViewIfNeeded();
    await settle(page); // the scroll would close the menu
    await menu.click();
    await page.getByTestId("card-menu-move").click();
    await page.locator('[data-testid="card-menu-status"][data-status="doing"]').click();
    const said = toast(page, "Blocked by ");
    await said.getByTestId("toast-reason").click();
    const long = `because ${"x".repeat(200)}`;
    await said.getByTestId("toast-reason-input").fill(long);
    await shot(page, "phone-form-light");
    const width = page.viewportSize()!.width;
    const box = (await said.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(width);
    await said.getByRole("button", { name: "Save reason" }).click();
    await expect(toast(page, "reason added to")).toBeVisible();
    await page.goto(r(`${p.base}/RSN/t/RSN-0004`));
    await expect(page.getByTestId("status-reason")).toContainText(long);
    await shot(page, "phone-reason-light");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await context.close();
  });
});
