// Starting a blocked ticket e2e (TCK-8aa8) — MUTATING, so it runs against a
// SPAWNED `ticket serve` on a HERMETIC temp project (`useProject`).
//
// Covers: the toast of a drag into doing and its Open blocker (the peek);
// an inherited blocker, said with `via`; a bulk move (a count, or the one
// blocked ticket by name); the detail page's status select; silence once
// the blocker is closed; a phone's width. Set TICKET_E2E_SHOTS=<dir> to
// also save review screenshots (board, bulk, detail; light, dark, phone).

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

test.describe("starting a blocked ticket (spawned server, hermetic project)", () => {
  const p = useProject("OBL", () => {
    cli(["task", "new", "Schema first", "--theme", "core"]); // OBL-0001
    cli(["task", "new", "Needs the schema"]); // OBL-0002
    cli(["task", "new", "Feature"]); // OBL-0003
    cli(["task", "new", "Slice of the feature", "--parent", r("OBL-0003")]); // OBL-0004
    cli(["task", "new", "Also needs the schema"]); // OBL-0005
    cli(["task", "new", "Free to go"]); // OBL-0006
    cli(["task", r("OBL-0002"), "link", "add", "blocked-by", r("OBL-0001")]);
    cli(["task", r("OBL-0003"), "link", "add", "blocked-by", r("OBL-0001")]);
    cli(["task", r("OBL-0005"), "link", "add", "blocked-by", r("OBL-0001")]);
    cli(["task", r("OBL-0005"), "link", "add", "blocked-by", r("OBL-0006")]);
  });
  const { cli, r } = p;

  const toast = (page: Page, text: string) =>
    page
      .locator('[data-testid="board-toast"], [data-testid="editor-toast"]')
      .filter({ hasText: r(text) })
      .last();
  const back = (...ids: string[]): void => ids.forEach((id) => void cli(["task", r(id), "move", "backlog"]));

  test("a drag into doing names the blocker; Open blocker peeks at it", async ({ page }) => {
    await page.goto(`${p.base}/OBL`);
    await dragTo(page, card(page, r("OBL-0002")), column(page, "doing"));
    const said = toast(page, "Blocked by OBL-0001.");
    await expect(said).toBeVisible();
    await expect(said.getByRole("button")).toHaveText(["Undo", "Open blocker", "Add reason"]);
    await shot(page, "board-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "board-dark");
    await said.getByTestId("toast-open-blocker").click();
    await expect(page).toHaveURL(new RegExp(`peek=${r("OBL-0001")}`));
    await expect(page.getByTestId("peek")).toContainText("Schema first");
    await shot(page, "peek-dark");
    back("OBL-0002");
  });

  test("bulk: one blocked ticket is named, several are counted", async ({ page }) => {
    await page.goto(`${p.base}/OBL`);
    const pick = async (...ids: string[]): Promise<void> => {
      for (const id of ids) await card(page, r(id)).click({ modifiers: ["Alt"] });
      await expect(page.getByTestId("bulk-count")).toHaveText(`${ids.length} selected`);
      await page.keyboard.press("4");
    };
    await pick("OBL-0002", "OBL-0006");
    const one = toast(page, "OBL-0002 is blocked by OBL-0001.");
    await expect(one.getByRole("button")).toHaveText(["Undo", "Open blocker", "Add reason"]);
    back("OBL-0002", "OBL-0006");
    await expect(column(page, "doing").getByTestId("ticket-card")).toHaveCount(0);
    await page.reload();
    await pick("OBL-0002", "OBL-0005");
    const both = toast(page, "2 have open blockers.");
    await expect(both.getByRole("button")).toHaveText(["Undo", /^Open OBL-/]); // one of the two
    await shot(page, "bulk-light");
    back("OBL-0002", "OBL-0005");
  });

  test("the detail page says it, with where an inherited blocker comes from", async ({ page }) => {
    await page.goto(r(`${p.base}/OBL/t/OBL-0004`));
    await page.getByTestId("header-status").selectOption("doing");
    const said = toast(page, "Blocked by OBL-0001 (via OBL-0003).");
    // The parent rule speaks on the same move; its action follows.
    await expect(said.getByRole("button")).toHaveText(["Open blocker", r("Move OBL-0003 to doing"), "Add reason"]);
    await shot(page, "detail-light");
    await said.getByTestId("toast-open-blocker").click();
    await expect(page).toHaveURL(new RegExp(`/t/${r("OBL-0001")}`));
    back("OBL-0004");
  });

  test("phone: the toast fits", async ({ browser }) => {
    const { defaultBrowserType: _, ...phone } = devices["iPhone 13"];
    const context = await browser.newContext(phone);
    const page = await context.newPage();
    await page.goto(`${p.base}/OBL/list`);
    const menu = card(page, r("OBL-0005")).getByTestId("card-menu-button");
    await menu.scrollIntoViewIfNeeded();
    await settle(page); // the scroll would close the menu
    await menu.click();
    await page.getByTestId("card-menu-move").click();
    await page.locator('[data-testid="card-menu-status"][data-status="doing"]').click();
    const said = toast(page, "Blocked by ");
    await expect(said).toContainText(r("OBL-0001"));
    await expect(said).toContainText(r("OBL-0006"));
    await shot(page, "phone-light");
    const width = page.viewportSize()!.width;
    const box = (await said.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(width);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await context.close();
  });

  test("a closed blocker says nothing", async ({ page }) => {
    cli(["task", r("OBL-0001"), "move", "done"]);
    await page.goto(`${p.base}/OBL`);
    await dragTo(page, card(page, r("OBL-0002")), column(page, "doing"));
    const moved = toast(page, "OBL-0002 → doing");
    await expect(moved.getByRole("button")).toHaveText(["Undo"]);
  });
});
