// History timeline e2e (TCK-0119) — against a SPAWNED `ticket serve` on a
// HERMETIC temp project (`useProject`, e2e/fixture.ts: a throwaway
// world, so the real registry and the dogfood project are never touched). The fixture's
// histories are written the way a pulled clone would bring them: a
// `history:` block hand-edited into each ticket.md, then `ticket sync`
// imports it (TCK-0118's import path, exercised end to end).
//
// Covers: the nav tab + route, the rendering rules (main span from todo,
// no bar for the final close but a marker, a reopened done keeps its bar,
// idea-only tickets behind the toggle), the summary line, the URL-synced
// filters (reload keeps them), the row link to the detail page, the
// forecast row (TCK-0120), and a live update (a CLI move lands on the open
// page through SSE).

import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

const DAY = 86_400_000;
const ago = (days: number): string =>
  new Date(Date.now() - days * DAY).toISOString().replace(/\.\d{3}Z$/, "Z");

test.describe("history (spawned server, hermetic temp project)", () => {
  /** Rewrite one ticket.md's status lines + history block (a pulled
   * clone's moves), for `ticket sync` to import. */
  function setHistory(id: string, entries: Array<[string, number]>): void {
    const taskDir = join(p.dir, "docs", "tasks");
    const dir = readdirSync(taskDir).find((name) => name.startsWith(`${id}-`));
    if (!dir) throw new Error(`no mirror dir for ${id}`);
    const path = join(taskDir, dir, "ticket.md");
    const tokens = entries.map(([status, days]) => [status, ago(days)] as const);
    const [lastStatus, lastAt] = tokens[tokens.length - 1]!;
    const closed = lastStatus === "done" || lastStatus === "canceled";
    let text = readFileSync(path, "utf8");
    text = text
      .replace(/^status: .*$/m, `status: ${lastStatus}`)
      .replace(/^closed:.*$/m, closed ? `closed: ${lastAt}` : "closed:")
      .replace(/^status_changed: .*$/m, `status_changed: ${lastAt}`)
      .replace(/^history:\n(?:- .*\n)*/m, `history:\n${tokens.map(([s, at]) => `- ${s}@${at}\n`).join("")}`);
    writeFileSync(path, text);
    // TCK-0130 moved the history out of the frontmatter: the pulled moves
    // arrive in history.log (imported with ticket.md as one unit).
    writeFileSync(
      join(taskDir, dir, "history.log"),
      tokens.map(([s, at]) => `${s}@${at}\n`).join(""),
    );
  }

  const p = useProject("HST", () => {
    cli(["task", "new", "Shipped feature", "--status", "todo", "--theme", "web-ui"]); // HST-0001
    cli(["task", "new", "Reopened bug", "--status", "todo"]); // HST-0002
    cli(["task", "new", "Fresh idea", "--status", "idea"]); // HST-0003
    cli(["task", "new", "Abandoned spike", "--status", "todo"]); // HST-0004
    setHistory(r("HST-0001"), [["idea", 20], ["todo", 12], ["doing", 8], ["done", 3]]);
    setHistory(r("HST-0002"), [["todo", 15], ["doing", 12], ["done", 9], ["todo", 6], ["doing", 2]]);
    setHistory(r("HST-0004"), [["todo", 10], ["canceled", 5]]);
    // TCK-0134: a rewritten history that drops the database's own entry
    // has DIVERGED (a conflict, never auto-imported) — the fixture takes
    // the file side deliberately, ticket by ticket (exit 2 while others
    // remain), then converges.
    for (const id of ["HST-0001", "HST-0002", "HST-0004"]) {
      try {
        cliRaw(["sync", "--keep-file", `${r(id)}:*`]);
      } catch (err) {
        if ((err as { status?: number }).status !== 2) throw err;
      }
    }
    cli(["sync"]);
  });
  const { cli, cliRaw, r } = p;

  const row = (page: import("@playwright/test").Page, id: string) =>
    page.locator(`[data-testid="history-row"][data-id="${id}"]`);
  /** The track cell right after a row's label (grid sibling). */
  const track = (page: import("@playwright/test").Page, id: string) =>
    page.locator(`[data-testid="history-row"][data-id="${id}"] + [data-testid="history-track"]`);

  test("the nav tab opens the timeline; rendering rules hold", async ({ page }) => {
    await page.goto(`${p.base}/HST`);
    await page.getByTestId("nav-timeline").click();
    await expect(page).toHaveURL(`${p.base}/HST/timeline`);
    await expect(page.getByTestId("nav-timeline")).toHaveAttribute("aria-current", "page");

    // Default status pick (todo and later): the idea ticket stays out.
    await expect(row(page, r("HST-0001"))).toBeVisible();
    await expect(row(page, r("HST-0002"))).toBeVisible();
    await expect(row(page, r("HST-0004"))).toBeVisible();
    await expect(row(page, r("HST-0003"))).toHaveCount(0);

    // Shipped: idea (faded, pre-todo) + todo + doing bars, no done bar, a
    // done marker.
    const shipped = track(page, r("HST-0001"));
    await expect(shipped.locator('[data-testid="history-bar"]')).toHaveCount(3);
    await expect(shipped.locator('[data-testid="history-bar"][data-status="idea"]')).toHaveClass(/pre/);
    await expect(shipped.locator('[data-status="todo"]')).toHaveCount(1);
    await expect(shipped.locator('[data-testid="history-bar"][data-status="done"]')).toHaveCount(0);
    await expect(shipped.locator('[data-testid="history-close"][data-status="done"]')).toHaveCount(1);

    // Reopened: the intermediate done IS a bar; still open, so no marker.
    const reopened = track(page, r("HST-0002"));
    await expect(reopened.locator('[data-testid="history-bar"][data-status="done"]')).toHaveCount(1);
    await expect(reopened.locator('[data-testid="history-close"]')).toHaveCount(0);

    // Canceled: a marker in the canceled color, the todo bar before it.
    await expect(track(page, r("HST-0004")).locator('[data-testid="history-close"][data-status="canceled"]')).toHaveCount(1);

    // The summary: 3 tickets, 2 closed, a cycle time.
    await expect(page.getByTestId("history-summary")).toContainText("3 tickets · 2 closed");
    await expect(page.getByTestId("history-summary")).toContainText("cycle time median");
  });

  test("the status menu filters by current status and rides the URL", async ({ page }) => {
    await page.goto(`${p.base}/HST/timeline`);
    await expect(row(page, r("HST-0003"))).toHaveCount(0); // idea: out by default
    // Pre-todo time is drawn faded whenever the ticket shows.
    await expect(track(page, r("HST-0001")).locator('[data-testid="history-bar"][data-status="idea"]')).toHaveCount(1);
    await page.getByTestId("history-filter-status").click();
    await page.getByTestId("history-status-idea").click();
    await page.getByTestId("history-status-done").click(); // menu stays open
    await page.keyboard.press("Escape");
    await expect(page).toHaveURL(/status=idea/);
    await expect(row(page, r("HST-0003"))).toBeVisible();
    await expect(row(page, r("HST-0001"))).toHaveCount(0); // done: unpicked
    await expect(page.getByTestId("history-filter-status")).toContainText("Idea, Todo, Doing, Canceled");
    await page.reload();
    await expect(row(page, r("HST-0003"))).toBeVisible();
    await expect(row(page, r("HST-0001"))).toHaveCount(0);
  });

  test("rows sort by most recent close by default, open tickets last", async ({ page }) => {
    await page.goto(`${p.base}/HST/timeline?status=todo&status=doing&status=done&status=canceled`);
    const ids = await page.locator('[data-testid="history-row"]').evaluateAll((els) =>
      els.map((el) => el.getAttribute("data-id")),
    );
    expect(ids).toEqual([r("HST-0001"), r("HST-0004"), r("HST-0002")]);
  });

  test("filters narrow, count, survive a reload and clear", async ({ page }) => {
    await page.goto(`${p.base}/HST/timeline`);
    await page.getByTestId("history-display").click();
    await page.getByTestId("history-filter-mode").selectOption("closed");
    await expect(row(page, r("HST-0002"))).toHaveCount(0);
    await expect(row(page, r("HST-0001"))).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("history-display-menu")).toHaveCount(0);
    await page.getByTestId("filter-theme").selectOption("web-ui");
    await expect(row(page, r("HST-0004"))).toHaveCount(0);
    await expect(page.getByTestId("filter-count")).toHaveText("2 filters");
    await page.reload();
    await expect(page.getByTestId("filter-theme")).toHaveValue("web-ui");
    await expect(row(page, r("HST-0004"))).toHaveCount(0);
    await page.getByTestId("filter-clear").click();
    await expect(row(page, r("HST-0004"))).toBeVisible();
    await expect(page).toHaveURL(`${p.base}/HST/timeline`);
  });

  test("a row opens its ticket in the peek; Esc closes, Open full page navigates", async ({ page }) => {
    await page.goto(`${p.base}/HST/timeline`);
    await row(page, r("HST-0002")).click();
    await expect(page).toHaveURL(r(`${p.base}/HST/timeline?peek=HST-0002`));
    const peek = page.getByTestId("history-peek");
    await expect(peek).toBeVisible();
    await expect(peek.getByTestId("detail")).toContainText("Reopened bug");
    await expect(row(page, r("HST-0002"))).toHaveAttribute("aria-current", "true");
    // Another row swaps the peek in place.
    await row(page, r("HST-0001")).click();
    await expect(page).toHaveURL(r(`${p.base}/HST/timeline?peek=HST-0001`));
    await page.keyboard.press("Escape");
    await expect(peek).toHaveCount(0);
    await expect(page).toHaveURL(`${p.base}/HST/timeline`);
    // Back in: the full page is one click away.
    await row(page, r("HST-0002")).click();
    await page.getByTestId("history-peek-full").click();
    await expect(page).toHaveURL(r(`${p.base}/HST/t/HST-0002`));
  });

  test("the timeline runs a screen past now and opens with now in view", async ({ page }) => {
    await page.goto(`${p.base}/HST/timeline`);
    const chart = page.getByTestId("history-chart");
    await expect(chart).toBeVisible();
    const geometry = await chart.evaluate((el) => {
      const today = el.querySelector(".today") as HTMLElement;
      const corner = el.querySelector(".corner") as HTMLElement;
      const visible = el.clientWidth - corner.offsetWidth;
      const nowX = today.offsetLeft;
      return { visible, nowX, scrollLeft: el.scrollLeft, scrollWidth: el.scrollWidth - corner.offsetWidth };
    });
    // About one screen of future after now…
    expect(geometry.scrollWidth - geometry.nowX).toBeGreaterThan(geometry.visible * 0.9);
    // …and now sits inside the visible window, not at its right edge.
    const onScreen = geometry.nowX - geometry.scrollLeft;
    expect(onScreen).toBeGreaterThan(geometry.visible * 0.5);
    expect(onScreen).toBeLessThan(geometry.visible * 0.8);
  });

  test("the forecast row shows by default; the toggle hides it and rides the URL", async ({ page }) => {
    await page.goto(`${p.base}/HST/timeline`);
    const toggle = page.getByTestId("history-forecast-toggle");
    await page.getByTestId("history-display").click();
    await expect(toggle).toBeChecked();
    await expect(page.getByTestId("history-legend")).toContainText("Canceled");
    // One doing ticket to finish; one done in the window (HST-0001).
    await expect(page.getByTestId("history-forecast-text")).toHaveText("1 to go · 0.6/wk");
    await expect(page.getByTestId("history-forecast-p50")).toHaveCount(1);
    await expect(page.getByTestId("history-forecast-p85")).toHaveCount(1);
    await expect(page.getByTestId("history-summary")).toContainText("forecast p50");
    // Not a narrowing filter: no count, no Clear.
    await expect(page.getByTestId("filter-count")).toHaveCount(0);
    await toggle.click();
    await expect(page.getByTestId("history-forecast")).toHaveCount(0);
    await expect(page).toHaveURL(`${p.base}/HST/timeline?forecast=0`);
    await page.reload();
    await expect(page.getByTestId("history-forecast")).toHaveCount(0);
    await page.getByTestId("history-display").click();
    await toggle.click();
    await expect(page.getByTestId("history-forecast")).toBeVisible();
    await expect(page).toHaveURL(`${p.base}/HST/timeline`);
  });

  test("a CLI move lands on the open page (SSE)", async ({ page }) => {
    await page.goto(`${p.base}/HST/timeline`);
    await expect(track(page, r("HST-0002")).locator('[data-testid="history-close"]')).toHaveCount(0);
    cli(["task", r("HST-0002"), "move", "done"]);
    await expect(track(page, r("HST-0002")).locator('[data-testid="history-close"][data-status="done"]')).toHaveCount(1, {
      timeout: 10_000,
    });
  });
});
