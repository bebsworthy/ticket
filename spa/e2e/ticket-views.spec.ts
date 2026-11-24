// The ticket views' URLs, shared filters and origins (TCK-jg75) — against a
// SPAWNED `ticket serve` over two HERMETIC temp projects (`useProject`).

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("ticket views (spawned server, hermetic temp projects)", () => {
  const p = useProject("TVW", (p) => {
    cli(["task", "new", "Parent feature", "--status", "doing"]); // 0001
    cli(["task", "new", "Store the edge", "--status", "todo", "--theme", "storage", "--parent", r("TVW-0001")]); // 0002
    cli(["task", "new", "Show the card", "--status", "todo", "--theme", "web-ui"]); // 0003
    cli(["task", r("TVW-0002"), "question", "add"], { input: "# Which store?\n\nIt matters.\n\n## Local\nFast.\n\n## Remote\nShared.\n" });
    const other = join(p.world, "other");
    mkdirSync(other, { recursive: true });
    p.cli(["init", "OTV", "--path", other]);
  });
  const { cli, r } = p;

  const at = (page: Page, path: string) => expect(page).toHaveURL(`${p.base}${r(path)}`);
  const card = (page: Page, id: string) => page.locator(`[data-testid="ticket-card"][data-id="${r(id)}"]`);
  const row = (page: Page, id: string) => page.locator(`[data-testid="history-row"][data-id="${r(id)}"]`);

  test("filters follow Board → Timeline → Board; each view keeps its own options; Back restores an entry", async ({ page }) => {
    await page.goto(`${p.base}/TVW`);
    await at(page, "/TVW/board");
    await page.getByTestId("filter-theme").selectOption("storage");
    await page.getByTestId("group-select").selectOption("theme");
    await expect(card(page, "TVW-0003")).toHaveCount(0);

    await page.getByTestId("nav-timeline").click();
    await at(page, "/TVW/timeline?theme=storage");
    await expect(row(page, "TVW-0002")).toBeVisible();
    await expect(row(page, "TVW-0003")).toHaveCount(0);
    await expect(page.getByTestId("filter-theme")).toHaveValue("storage");
    await page.getByTestId("history-filter-range").selectOption("7d");
    await page.getByTestId("filter-text").fill("store");

    await page.getByTestId("nav-board").click();
    await at(page, "/TVW/board?theme=storage&q=store&group=theme");
    await expect(card(page, "TVW-0002")).toBeVisible();
    await expect(page.getByTestId("filter-text")).toHaveValue("store");
    await page.getByTestId("filter-clear").click();
    await at(page, "/TVW/board?group=theme");
    await page.getByTestId("nav-timeline").click();
    await at(page, "/TVW/timeline?range=7d");

    await page.goBack(); // the board, cleared
    await at(page, "/TVW/board?group=theme");
    await expect(card(page, "TVW-0003")).toBeVisible();
    await page.goBack(); // the timeline, filtered
    await at(page, "/TVW/timeline?theme=storage&q=store&range=7d");
    await expect(page.getByTestId("filter-theme")).toHaveValue("storage");
    await expect(row(page, "TVW-0003")).toHaveCount(0);
  });

  test("List has its own URL, a reload keeps it, and Board ↔ List refetches nothing", async ({ page }) => {
    await page.goto(`${p.base}/TVW/list`);
    await expect(page.getByTestId("board-list")).toBeVisible();
    await page.reload();
    await expect(page.getByTestId("board-list")).toBeVisible();
    await expect(card(page, "TVW-0003")).toBeVisible();
    const lists: string[] = [];
    page.on("request", (request) => {
      if (/\/tasks(\?|$)/.test(request.url())) lists.push(request.url());
    });
    await page.getByTestId("nav-board").click();
    await expect(page.getByTestId("board-columns")).toBeVisible();
    await page.getByTestId("nav-list").click();
    await expect(page.getByTestId("board-list")).toBeVisible();
    expect(lists).toEqual([]);
    // A peek stays with the view it was opened on.
    await card(page, "TVW-0003").getByTestId("card-title").click();
    await expect(page.getByTestId("peek")).toBeVisible();
    await page.getByTestId("nav-timeline").click();
    await expect(page.locator(".peek")).toHaveCount(0);
    await page.goBack();
    await expect(page.getByTestId("peek").getByTestId("copy-id")).toHaveText(r("TVW-0003"));
  });

  test("old links: /CODE?parent= and /CODE/history", async ({ page }) => {
    await page.goto(`${p.base}${r("/TVW?parent=TVW-0001")}`);
    await at(page, "/TVW/board?parent=TVW-0001");
    await expect(page.getByTestId("filter-parent")).toContainText(r("Children of TVW-0001"));
    await expect(card(page, "TVW-0002")).toBeVisible();
    await expect(card(page, "TVW-0003")).toHaveCount(0);
    await page.getByTestId("nav-timeline").click();
    await at(page, "/TVW/timeline?parent=TVW-0001");
    await expect(row(page, "TVW-0002")).toBeVisible();
    await expect(row(page, "TVW-0001")).toHaveCount(0);

    await page.goto(`${p.base}/TVW/history?range=7d`);
    await at(page, "/TVW/timeline?range=7d");
    await expect(page.getByTestId("history-filter-range")).toHaveValue("7d");
  });

  test("Esc on a ticket opened from the timeline goes back there — after Decide, and after a reload", async ({ page }) => {
    await page.goto(`${p.base}/TVW/timeline?theme=storage`);
    await row(page, "TVW-0002").click();
    await page.getByTestId("history-peek-full").click();
    await at(page, "/TVW/t/TVW-0002");
    await expect(page.getByTestId("nav-timeline")).toHaveAttribute("aria-current", "page");
    await page.getByTestId("decide-open").click();
    await expect(page.getByTestId("decide-column")).toBeVisible();
    await page.getByTestId("decide-column").getByTestId("decision-panel").waitFor();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("decide-column")).toHaveCount(0);
    await page.reload();
    await expect(page.getByTestId("detail-title")).toHaveText("Store the edge");
    await expect(page.getByTestId("nav-timeline")).toHaveAttribute("aria-current", "page");
    await expect(page.getByTestId("crumb-project")).toHaveAttribute("href", "/TVW/timeline?theme=storage");
    await page.keyboard.press("Escape");
    await at(page, "/TVW/timeline?theme=storage");
    await expect(row(page, "TVW-0002")).toBeVisible();
  });

  test("a project switch keeps the view and drops the filters", async ({ page }) => {
    await page.goto(`${p.base}/TVW/timeline?theme=storage&range=7d`);
    await expect(row(page, "TVW-0002")).toBeVisible();
    await page.getByTestId("project-switcher").selectOption("OTV");
    await at(page, "/OTV/timeline");
    await expect(page.getByTestId("filter-theme")).toHaveValue("");
    await page.getByTestId("project-switcher").selectOption("TVW");
    await at(page, "/TVW/timeline");
  });

  test("New ticket from Plan opens the composer on the last of Board and List", async ({ page }) => {
    await page.goto(`${p.base}/TVW/list`);
    await expect(page.getByTestId("board-list")).toBeVisible();
    await page.getByTestId("nav-plan").click();
    await at(page, "/TVW/plan");
    await page.getByTestId("nav-new-ticket").click();
    await at(page, "/TVW/list");
    await expect(page.getByTestId("ticket-composer")).toBeVisible();
    // `/` belongs to the composer's page only once it is closed.
    await page.getByTestId("composer-title").press("Escape");
    await expect(page.getByTestId("ticket-composer")).toHaveCount(0);
    await page.keyboard.press("/");
    await expect(page.getByTestId("filter-text")).toBeFocused();
  });

  test("the Display menu: marked while it narrows, picks stay across views", async ({ page }) => {
    await page.goto(`${p.base}/TVW/timeline`);
    await page.getByTestId("history-display").click();
    await page.getByTestId("history-filter-mode").selectOption("closed");
    await expect(page.getByTestId("history-filter-mode")).toBeVisible(); // stays open
    await page.getByTestId("history-group").selectOption("parent");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("history-display")).toHaveClass(/active/);
    await expect(page.getByTestId("filter-count")).toHaveText("1 filter");
    await page.getByTestId("nav-plan").click();
    await page.getByTestId("nav-timeline").click();
    await at(page, "/TVW/timeline?mode=closed&group=parent");
    await page.getByTestId("filter-clear").click();
    await at(page, "/TVW/timeline?group=parent");
    await expect(page.getByTestId("history-display")).not.toHaveClass(/active/);
  });
});
