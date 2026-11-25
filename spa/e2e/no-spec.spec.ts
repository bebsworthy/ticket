// Todo without a spec e2e (TCK-ma7j) — MUTATING, so it runs against a
// SPAWNED `ticket serve` on a HERMETIC temp project (`useProject`).
//
// Covers: the `no spec` badge on todo cards and rows only, going when the
// spec is written elsewhere (SSE); the toast of a drag into todo, its
// Write spec (the spec editor, saved) and Move to backlog; the detail
// page's status select; the composer's default and a lane's `+`. Set
// TICKET_E2E_SHOTS=<dir> to also save review screenshots (board, list,
// detail; light, dark, phone).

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

const LINE = "No spec yet. Todo means ready to implement.";

test.describe("todo without a spec (spawned server, hermetic project)", () => {
  const p = useProject("NSP", () => {
    cli(["task", "new", "Specified work", "--status", "todo"]); // NSP-0001
    cli(["task", r("NSP-0001"), "spec", "set"], { input: "# Plan\n\nDo it.\n" });
    cli(["task", "new", "Bare todo", "--status", "todo", "--theme", "web-ui"]); // NSP-0002
    cli(["task", "new", "Parked thought"]); // NSP-0003 (backlog)
    cli(["task", "new", "Half an idea with a title long enough to need two lines on a card", "--status", "idea"]); // NSP-0004
    cli(["task", "new", "Started bare", "--status", "doing"]); // NSP-0005
  });
  const { cli, r } = p;

  const badge = (page: Page, id: string) => card(page, r(id)).getByTestId("card-no-spec");
  const toast = (page: Page, text: string) =>
    page.locator('[data-testid="board-toast"], [data-testid="editor-toast"]').filter({ hasText: text });
  const status = (id: string): string => cli(["task", r(id)]);

  test("the badge marks todo cards without a spec, and leaves with the spec", async ({ page }) => {
    await page.goto(`${p.base}/NSP`);
    await expect(badge(page, "NSP-0002")).toHaveText("no spec");
    await expect(page.getByTestId("card-no-spec")).toHaveCount(1);
    await page.getByTestId("nav-list").click();
    await expect(badge(page, "NSP-0002")).toBeVisible();
    await expect(page.getByTestId("card-no-spec")).toHaveCount(1);
    await shot(page, "list");
    cli(["task", r("NSP-0002"), "spec", "set"], { input: "# Now there is one\n\nText.\n" });
    await expect(page.getByTestId("card-no-spec")).toHaveCount(0, { timeout: 5000 });
  });

  test("a drag into todo: toast with both actions; Move to backlog parks it", async ({ page }) => {
    await page.goto(`${p.base}/NSP`);
    await dragTo(page, card(page, r("NSP-0003")), column(page, "todo"));
    const said = toast(page, LINE);
    await expect(said).toBeVisible();
    await expect(said.getByRole("button")).toHaveText(["Write spec", "Move to backlog", "Add reason"]);
    await expect(badge(page, "NSP-0003")).toBeVisible();
    await shot(page, "board-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "board-dark");
    await said.getByTestId("toast-park").click();
    await expect(column(page, "backlog").locator(`[data-id="${r("NSP-0003")}"]`)).toBeVisible();
    await expect(said).toHaveCount(0);
    expect(status("NSP-0003")).toContain("[BACKLOG]");
  });

  test("Write spec opens the spec in the editor; saving it clears the badge", async ({ page }) => {
    await page.goto(`${p.base}/NSP`);
    await dragTo(page, card(page, r("NSP-0004")), column(page, "todo"));
    const said = toast(page, LINE);
    await expect(said.getByRole("button")).toHaveText(["Undo", "Write spec", "Move to backlog", "Add reason"]);
    await said.getByTestId("toast-write-spec").click();
    await expect(page).toHaveURL(new RegExp(`/t/${r("NSP-0004")}`));
    await expect(page.getByTestId("editor-source")).toBeVisible();
    await page.getByTestId("editor-source").fill("# The plan\n\nText.\n");
    await page.keyboard.press("ControlOrMeta+s");
    await expect.poll(() => cli(["task", r("NSP-0004"), "spec"])).toContain("The plan");
    await page.goto(`${p.base}/NSP`);
    await expect(card(page, r("NSP-0004"))).toBeVisible();
    await expect(badge(page, "NSP-0004")).toHaveCount(0);
  });

  test("the detail page says it too, and opens its own spec", async ({ page }) => {
    await page.goto(r(`${p.base}/NSP/t/NSP-0005`));
    await page.getByTestId("header-status").selectOption("todo");
    const said = toast(page, LINE);
    await expect(said.getByRole("button")).toHaveText(["Write spec", "Move to backlog", "Add reason"]);
    await shot(page, "detail-light");
    await said.getByTestId("toast-write-spec").click();
    await expect(page.getByTestId("editor-source")).toBeFocused();
    await expect(page.getByTestId("editor-source")).toHaveValue("");
    await page.getByTestId("header-status").selectOption("doing");
    await page.getByTestId("header-status").selectOption("todo");
    await toast(page, LINE).last().getByTestId("toast-park").click();
    await expect(page.getByTestId("header-status")).toHaveValue("backlog");
  });

  test("the composer starts in backlog; a lane's + keeps its lane and warns", async ({ page }) => {
    await page.goto(`${p.base}/NSP`);
    await page.getByTestId("nav-new-ticket").click();
    await expect(page.getByTestId("composer-status")).toHaveValue("backlog");
    await page.getByTestId("composer-cancel").click();
    await column(page, "todo").getByTestId("column-new").click();
    await expect(page.getByTestId("composer-status")).toHaveValue("todo");
    await page.getByTestId("composer-title").fill("Straight to todo");
    await page.keyboard.press("Enter");
    await expect(toast(page, LINE)).toContainText("created NSP-");
    await toast(page, LINE).getByTestId("toast-park").click();
    await expect(column(page, "backlog").getByText("Straight to todo")).toBeVisible();
  });

  test("phone: the badge and the toast fit", async ({ browser }) => {
    const { defaultBrowserType: _, ...phone } = devices["iPhone 13"];
    const context = await browser.newContext(phone);
    const page = await context.newPage();
    cli(["task", r("NSP-0003"), "move", "idea"]);
    cli(["task", "new", "Bare todo with a title that fills a phone row and more", "--status", "todo", "--theme", "web-ui"]);
    await page.goto(`${p.base}/NSP/list`);
    const noSpec = page.getByTestId("card-no-spec");
    await expect(noSpec).toHaveCount(1);
    // Wrapped under the theme chip, so the title keeps its room.
    const [themed, under] = [await noSpec.locator("xpath=preceding-sibling::*[1]").boundingBox(), await noSpec.boundingBox()];
    expect(under!.y).toBeGreaterThanOrEqual(themed!.y + themed!.height);
    const menu = card(page, r("NSP-0003")).getByTestId("card-menu-button");
    await menu.scrollIntoViewIfNeeded();
    await settle(page); // the scroll would close the menu
    await menu.click();
    await page.getByTestId("card-menu-move").click();
    await page.locator('[data-testid="card-menu-status"][data-status="todo"]').click();
    const said = toast(page, LINE);
    await expect(said).toBeVisible();
    await expect(noSpec).toHaveCount(2);
    await shot(page, "phone-list");
    const width = page.viewportSize()!.width;
    for (const box of [await said.boundingBox(), await noSpec.first().boundingBox()]) {
      expect(box!.x).toBeGreaterThanOrEqual(0);
      expect(box!.x + box!.width).toBeLessThanOrEqual(width);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await page.emulateMedia({ colorScheme: "dark" });
    await page.goto(`${p.base}/NSP/board`);
    await column(page, "todo").scrollIntoViewIfNeeded();
    await expect(noSpec).toHaveCount(2);
    await shot(page, "phone-board-dark");
    await context.close();
  });
});
