// The sidebar shell (TCK-f5at): the project menu by mouse and keyboard,
// its counts, the fold (button, `[`, default per width, remembered), and
// the pages beside it at 1100px. The phone panel is in mobile.spec.ts.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { settle, useProject } from "./fixture.ts";
import { expectProject, switchProject } from "./helpers.ts";

const QUESTION = "# Which way?\n\nContext for the choice.\n\n## Left\nBody.\n\n## Right\nBody.\n";

test.describe("sidebar (spawned server, two hermetic projects)", () => {
  const p = useProject("SBA", (p) => {
    p.cli(["task", "new", "Sidebar fixture one", "--status", "todo"]); // SBA-0001
    p.cli(["task", "new", "Sidebar fixture two", "--status", "doing"]); // SBA-0002
    p.cli(["task", "SBA-0001", "question", "add"], { input: QUESTION });
    p.cli(["task", "SBA-0002", "question", "add"], { input: QUESTION });
    const other = join(p.world, "other");
    mkdirSync(other, { recursive: true });
    p.cli(["init", "SBB", "--path", other]);
    p.cliRaw(["task", "new", "The other one"], { cwd: other });
  });
  const { r } = p;

  const row = (page: Page, code: string) => page.locator(`[data-testid="project-item"][data-code="${code}"]`);
  const sidebar = (page: Page) => page.getByTestId("sidebar");
  const width = async (page: Page): Promise<number> => (await sidebar(page).boundingBox())!.width;
  const overflow = (page: Page) =>
    page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);

  test.use({ viewport: { width: 1400, height: 800 } });

  test("the project menu: counts read on open, links, the current project checked", async ({ page }) => {
    const reads: string[] = [];
    page.on("request", (request) => {
      const url = new URL(request.url());
      if (url.pathname === "/api/questions") reads.push(url.search);
    });
    await page.goto(`${p.base}/SBA/list`);
    await expect(page.getByTestId("board")).toBeVisible();
    await settle(page);
    expect(reads).toEqual([]);
    await page.getByTestId("project-switcher").click();
    await expect(row(page, "SBA").locator(".count")).toHaveText("2");
    expect(reads).toEqual(["?status=open"]);
    await expect(row(page, "SBA")).toContainText("2 open");
    await expect(row(page, "SBA")).toHaveAttribute("aria-current", "true");
    await expect(row(page, "SBB")).toContainText("1 open");
    await expect(row(page, "SBB")).not.toHaveAttribute("aria-current", "true");
    await expect(row(page, "SBB").locator(".count")).toHaveCount(0);
    await expect(page.getByTestId("project-item-all").locator(".count")).toHaveText("2");
    // Switching keeps the view.
    await expect(row(page, "SBB")).toHaveAttribute("href", "/SBB/list");
    await row(page, "SBB").click();
    await expect(page).toHaveURL(`${p.base}/SBB/list`);
    await expectProject(page, "SBB");
    await expect(page.getByTestId("project-menu")).toHaveCount(0);
    // It opens afresh, and a ⌘-click opens a tab and stays here.
    await page.getByTestId("project-switcher").click();
    await expect(row(page, "SBA").locator(".count")).toHaveText("2");
    expect(reads).toEqual(["?status=open", "?status=open"]);
    const tab = page.context().waitForEvent("page");
    await row(page, "SBA").click({ modifiers: ["ControlOrMeta"] });
    await (await tab).close();
    await expectProject(page, "SBB");
    await switchProject(page, { all: true }).catch(() => undefined);
    await expect(page).toHaveURL(`${p.base}/q`);
    await expect(page.getByTestId("project-switcher")).toContainText("All questions");
    await expect(sidebar(page).getByTestId("nav-board")).toHaveCount(0);
    for (const id of ["nav-palette", "nav-help", "theme-toggle", "nav-fold"]) {
      await expect(sidebar(page).getByTestId(id)).toBeVisible();
    }
  });

  test("the project menu by keyboard: arrows, Enter; Esc gives the focus back", async ({ page }) => {
    await page.goto(`${p.base}/SBA/board`);
    await expect(page.getByTestId("board")).toBeVisible();
    const button = page.getByTestId("project-switcher");
    await button.focus();
    await page.keyboard.press("Enter");
    await expect(row(page, "SBA")).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(row(page, "SBB")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("project-menu")).toHaveCount(0);
    await expect(button).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(row(page, "SBA")).toBeFocused();
    await page.keyboard.press("End");
    await expect(page.getByTestId("project-item-all")).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(`${p.base}/q`);
  });

  test("the project menu keeps a key pressed the moment it has the focus", async ({ page }) => {
    await page.goto(`${p.base}/SBA/board`);
    await expect(page.getByTestId("board")).toBeVisible();
    // The press comes from the first row's own focus: no frame in between.
    await page.evaluate(() => {
      const press = (event: FocusEvent): void => {
        const item = event.target as HTMLElement;
        if (item.dataset.testid !== "project-item") return;
        document.removeEventListener("focusin", press);
        item.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true, cancelable: true }));
      };
      document.addEventListener("focusin", press);
    });
    await page.getByTestId("project-switcher").focus();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("project-menu")).toBeVisible();
    await settle(page);
    await expect(row(page, "SBB")).toBeFocused();
    // It folds under the open menu: the focus stays on its row.
    await page.setViewportSize({ width: 1000, height: 800 });
    await expect.poll(() => width(page)).toBe(52);
    await settle(page);
    await expect(row(page, "SBB")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("project-switcher")).toBeFocused();
  });

  test("the fold: by button and `[`, with its focus, remembered after a reload", async ({ page }) => {
    await page.goto(`${p.base}/SBA/board`);
    await expect(page.getByTestId("board")).toBeVisible();
    const fold = page.getByTestId("nav-fold");
    expect(await width(page)).toBe(208);
    await fold.click();
    await expect.poll(() => width(page)).toBe(52);
    await expect(fold).toBeFocused();
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    // The rail: icons that keep their names, and the question count.
    await expect(sidebar(page).getByRole("link", { name: "Board" })).toBeVisible();
    await expect(page.getByTestId("nav-timeline")).toHaveAttribute("title", "Timeline");
    await expect(page.getByTestId("nav-questions-badge")).toHaveText("2");
    const badge = (await page.getByTestId("nav-questions-badge").boundingBox())!;
    expect(badge.x + badge.width).toBeLessThanOrEqual(52);
    await page.reload();
    await expect(page.getByTestId("board")).toBeVisible();
    expect(await width(page)).toBe(52);
    await page.keyboard.press("[");
    await expect.poll(() => width(page)).toBe(208);
    await page.reload();
    await expect(page.getByTestId("board")).toBeVisible();
    expect(await width(page)).toBe(208);
    // Not while typing.
    await page.getByTestId("filter-text").focus();
    await page.keyboard.press("[");
    await expect(page.getByTestId("filter-text")).toHaveValue("[");
    expect(await width(page)).toBe(208);
  });

  test("nothing stored: folded below 1200px, live; a choice stays", async ({ page }) => {
    await page.goto(`${p.base}/SBA/board`);
    await expect(page.getByTestId("board")).toBeVisible();
    expect(await width(page)).toBe(208);
    await page.setViewportSize({ width: 1199, height: 800 });
    await expect.poll(() => width(page)).toBe(52);
    await page.setViewportSize({ width: 1200, height: 800 });
    await expect.poll(() => width(page)).toBe(208);
    await page.setViewportSize({ width: 1000, height: 800 });
    await expect.poll(() => width(page)).toBe(52);
    await page.getByTestId("nav-fold").click();
    await expect.poll(() => width(page)).toBe(208);
    await page.setViewportSize({ width: 1400, height: 800 });
    await page.setViewportSize({ width: 1000, height: 800 });
    await settle(page);
    expect(await width(page)).toBe(208);
    // At phone width the panel takes over; the choice is still there after.
    await page.setViewportSize({ width: 700, height: 800 });
    await expect(page.getByTestId("phone-row")).toBeVisible();
    await expect(sidebar(page)).toHaveCount(0);
    await page.setViewportSize({ width: 1000, height: 800 });
    await expect.poll(() => width(page)).toBe(208);
  });

  test("1100px with the sidebar open: Board, Questions, a ticket — no sideways scroll", async ({ page }) => {
    await page.setViewportSize({ width: 1100, height: 700 });
    await page.addInitScript(() => localStorage.setItem("ticket.spa.sidebar", "open"));
    await page.goto(`${p.base}/SBA/board`);
    await expect(page.getByTestId("ticket-card").first()).toBeVisible();
    expect(await overflow(page)).toBe(0);
    // The board fills the window exactly: the page itself does not scroll.
    expect(await page.evaluate(() => document.documentElement.scrollHeight - innerHeight)).toBe(0);
    await page.goto(`${p.base}/SBA/q`);
    const list = page.getByTestId("inbox-row").first();
    await expect(list).toBeVisible();
    expect(await overflow(page)).toBe(0);
    // Stacked by the page's width (892px), not the window's.
    const panel = (await page.getByTestId("inbox-panel").boundingBox())!;
    const first = (await list.boundingBox())!;
    expect(panel.y).toBeGreaterThan(first.y + first.height);
    await page.keyboard.press("[");
    await expect
      .poll(async () => (await page.getByTestId("inbox-panel").boundingBox())!.x)
      .toBeGreaterThan(first.x + 200);
    await page.goto(r(`${p.base}/SBA/t/SBA-0001`));
    await expect(page.getByTestId("detail-title")).toBeVisible();
    expect(await overflow(page)).toBe(0);
    await page.goto(r(`${p.base}/SBA/t/SBA-0001?tab=spec`));
    await expect(page.getByTestId("detail-title")).toBeVisible();
    expect(await overflow(page)).toBe(0);
  });

  test("the question inbox fills the window, and yields exactly the docked drawer's width", async ({ page }) => {
    await page.goto(r(`${p.base}/SBA/q`));
    await expect(page.getByTestId("inbox-panel")).toBeVisible();
    const split = page.getByTestId("inbox-split");
    const before = (await split.boundingBox())!;
    expect(before.y + before.height).toBeGreaterThanOrEqual(800 - 24);
    await page.keyboard.press("o");
    const drawer = page.locator("aside.peek");
    await expect(drawer).toBeVisible();
    const box = (await drawer.boundingBox())!;
    expect(Math.round(box.width)).toBe((1400 - 208) / 2);
    const after = (await split.boundingBox())!;
    expect(Math.abs(box.x - (after.x + after.width))).toBeLessThan(16);
    expect(after.x + after.width).toBeLessThanOrEqual(box.x);
  });

  test("the sidebar stays put while a long page scrolls", async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 320 });
    await page.goto(r(`${p.base}/SBA/t/SBA-0001`));
    await expect(page.getByTestId("detail-title")).toBeVisible();
    await page.evaluate(() => window.scrollTo(0, 200));
    expect(await page.evaluate(() => window.scrollY)).toBeGreaterThan(0);
    const box = (await sidebar(page).boundingBox())!;
    expect(Math.abs(box.y)).toBeLessThan(1);
    expect(box.height).toBe(320);
  });
});
