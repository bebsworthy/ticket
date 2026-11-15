// History timeline e2e (TCK-0119) — against a SPAWNED `ticket serve` on a
// HERMETIC temp project (the board.spec pattern: throwaway $HOME, so the
// real registry and the dogfood project are never touched). The fixture's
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

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { Ids, isTaskNew } from "./ids.ts";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");
// unique; see TCK-thyp
const port = Number(process.env.TICKET_E2E_HISTORY_PORT ?? 7898);
const base = `http://127.0.0.1:${port}`;

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);

if (!existsSync(bin)) throw new Error("history e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("history e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

const DAY = 86_400_000;
const ago = (days: number): string =>
  new Date(Date.now() - days * DAY).toISOString().replace(/\.\d{3}Z$/, "Z");

test.describe("history (spawned server, hermetic temp project)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;

  function cliRaw(args: string[]): string {
    return execFileSync(bin, args, {
      cwd: project,
      env: { ...process.env, HOME: home },
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
    });
  }

  function cli(args: string[]): string {
    const out = cliRaw(ids.args(args));
    if (isTaskNew(args)) ids.learnOutput(out);
    return out;
  }

  /** Rewrite one ticket.md's status lines + history block (a pulled
   * clone's moves), for `ticket sync` to import. */
  function setHistory(id: string, entries: Array<[string, number]>): void {
    const taskDir = join(project, "docs", "tasks");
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

  test.beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), "ticket-history-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "HST", "--path", project]);
    cli(["task", "new", "Shipped feature", "--theme", "web-ui"]); // HST-0001
    cli(["task", "new", "Reopened bug"]); // HST-0002
    cli(["task", "new", "Fresh idea", "--status", "idea"]); // HST-0003
    cli(["task", "new", "Abandoned spike"]); // HST-0004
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

    server = spawn(bin, ["serve", "--port", String(port), "--no-open"], {
      cwd: project,
      env: { ...process.env, HOME: home, TICKET_SPA_DIR: dist },
      stdio: ["ignore", "pipe", "pipe"],
    });
    server.stdout?.on("data", () => undefined);
    server.stderr?.on("data", () => undefined);
    const deadline = Date.now() + 30_000;
    for (;;) {
      try {
        const response = await fetch(`${base}/api/health`);
        if (response.ok) break;
      } catch {
        // not up yet
      }
      if (Date.now() > deadline) throw new Error("fixture server never became healthy");
      await new Promise((resolve_) => setTimeout(resolve_, 200));
    }
  });

  test.afterAll(async () => {
    server?.kill("SIGTERM");
    await new Promise((resolve_) => {
      const timer = setTimeout(resolve_, 2000);
      server?.once("exit", () => {
        clearTimeout(timer);
        resolve_(null);
      });
    });
    if (home) rmSync(home, { recursive: true, force: true });
  });

  const row = (page: import("@playwright/test").Page, id: string) =>
    page.locator(`[data-testid="history-row"][data-id="${id}"]`);
  /** The track cell right after a row's label (grid sibling). */
  const track = (page: import("@playwright/test").Page, id: string) =>
    page.locator(`[data-testid="history-row"][data-id="${id}"] + [data-testid="history-track"]`);

  test("the nav tab opens the timeline; rendering rules hold", async ({ page }) => {
    await page.goto(`${base}/HST`);
    await page.getByTestId("nav-history").click();
    await expect(page).toHaveURL(`${base}/HST/history`);
    await expect(page.getByTestId("nav-history")).toHaveAttribute("aria-current", "page");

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
    await page.goto(`${base}/HST/history`);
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
    await page.goto(`${base}/HST/history?status=todo&status=doing&status=done&status=canceled`);
    const ids = await page.locator('[data-testid="history-row"]').evaluateAll((els) =>
      els.map((el) => el.getAttribute("data-id")),
    );
    expect(ids).toEqual([r("HST-0001"), r("HST-0004"), r("HST-0002")]);
  });

  test("filters narrow, count, survive a reload and clear", async ({ page }) => {
    await page.goto(`${base}/HST/history`);
    await page.getByTestId("history-filter-mode").selectOption("closed");
    await expect(row(page, r("HST-0002"))).toHaveCount(0);
    await expect(row(page, r("HST-0001"))).toBeVisible();
    await page.getByTestId("history-filter-theme").selectOption("web-ui");
    await expect(row(page, r("HST-0004"))).toHaveCount(0);
    await expect(page.getByTestId("history-filter-count")).toHaveText("2 filters");
    await page.reload();
    await expect(page.getByTestId("history-filter-theme")).toHaveValue("web-ui");
    await expect(row(page, r("HST-0004"))).toHaveCount(0);
    await page.getByTestId("history-filter-clear").click();
    await expect(row(page, r("HST-0004"))).toBeVisible();
    await expect(page).toHaveURL(`${base}/HST/history`);
  });

  test("a row opens its ticket in the peek; Esc closes, Open full page navigates", async ({ page }) => {
    await page.goto(`${base}/HST/history`);
    await row(page, r("HST-0002")).click();
    await expect(page).toHaveURL(r(`${base}/HST/history?peek=HST-0002`));
    const peek = page.getByTestId("history-peek");
    await expect(peek).toBeVisible();
    await expect(peek.getByTestId("detail")).toContainText("Reopened bug");
    await expect(row(page, r("HST-0002"))).toHaveAttribute("aria-current", "true");
    // Another row swaps the peek in place.
    await row(page, r("HST-0001")).click();
    await expect(page).toHaveURL(r(`${base}/HST/history?peek=HST-0001`));
    await page.keyboard.press("Escape");
    await expect(peek).toHaveCount(0);
    await expect(page).toHaveURL(`${base}/HST/history`);
    // Back in: the full page is one click away.
    await row(page, r("HST-0002")).click();
    await page.getByTestId("history-peek-full").click();
    await expect(page).toHaveURL(r(`${base}/HST/t/HST-0002`));
  });

  test("the timeline runs a screen past now and opens with now in view", async ({ page }) => {
    await page.goto(`${base}/HST/history`);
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
    await page.goto(`${base}/HST/history`);
    await expect(page.getByTestId("history-forecast-toggle")).toHaveAttribute("aria-pressed", "true");
    // One doing ticket to finish; one done in the window (HST-0001).
    await expect(page.getByTestId("history-forecast-text")).toHaveText("1 to go · 0.6/wk");
    await expect(page.getByTestId("history-forecast-p50")).toHaveCount(1);
    await expect(page.getByTestId("history-forecast-p85")).toHaveCount(1);
    await expect(page.getByTestId("history-summary")).toContainText("forecast p50");
    // Not a narrowing filter: no count, no Clear.
    await expect(page.getByTestId("history-filter-count")).toHaveCount(0);
    await page.getByTestId("history-forecast-toggle").click();
    await expect(page.getByTestId("history-forecast")).toHaveCount(0);
    await expect(page).toHaveURL(`${base}/HST/history?forecast=0`);
    await page.reload();
    await expect(page.getByTestId("history-forecast")).toHaveCount(0);
    await page.getByTestId("history-forecast-toggle").click();
    await expect(page.getByTestId("history-forecast")).toBeVisible();
    await expect(page).toHaveURL(`${base}/HST/history`);
  });

  test("a CLI move lands on the open page (SSE)", async ({ page }) => {
    await page.goto(`${base}/HST/history`);
    await expect(track(page, r("HST-0002")).locator('[data-testid="history-close"]')).toHaveCount(0);
    cli(["task", r("HST-0002"), "move", "done"]);
    await expect(track(page, r("HST-0002")).locator('[data-testid="history-close"][data-status="done"]')).toHaveCount(1, {
      timeout: 10_000,
    });
  });
});
