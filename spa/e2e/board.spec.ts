// Board e2e (TCK-0024) — the MUTATING half of the Playwright split: the
// repo's own dogfood project stays read-only (e2e/smoke.spec.ts), while
// everything here runs against a SPAWNED `ticket serve` on a HERMETIC
// temp project seeded via the CLI:
//
//   - a throwaway $HOME (the global registry lives under
//     ~/.config/ticket — injected so nothing touches the real one),
//   - `ticket init` + a fixture (mixed statuses, a blocked ticket,
//     tickets with open questions),
//   - the built debug binary serves the BUILT dist on a second port.
//
// Covers: pointer drag -> persisted status (reload keeps the column),
// mocked-422 revert + toast, the keyboard menu move, badge rendering,
// closed-group collapse + localStorage persistence, the two-tab SSE
// test (two real browser contexts; a CLI subprocess `move` flips a card
// in both within the ~1s SSE budget), the new-ticket composer's
// keyboard contract (Enter creates, Escape cancels — TCK-0049), the
// filters' URL contract (reload persistence, deep links, sort in the
// URL — TCK-0051), the grouping lens (headers/counts, URL, drag
// under groups — TCK-0059), and multi-select + bulk status (x sweep,
// bulk bar, Esc — TCK-0058).

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";

const here = dirname(fileURLToPath(import.meta.url)); // spa/e2e
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");
const port = Number(process.env.TICKET_E2E_FIXTURE_PORT ?? 7887);
const base = `http://127.0.0.1:${port}`;

if (!existsSync(bin)) throw new Error("board e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("board e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

test.describe("board (spawned server, hermetic temp project)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;

  function cli(args: string[], options: { input?: string } = {}): string {
    return execFileSync(bin, args, {
      cwd: project,
      env: { ...process.env, HOME: home },
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
      ...(options.input !== undefined ? { input: options.input } : {}),
    });
  }

  test.beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), "ticket-board-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "BRD", "--path", project]);

    // The fixture: mixed statuses, a seeded theme, a blocked ticket, open
    // questions — the badge surface the acceptance names. (`init` seeds
    // the nine default themes, web-ui included — no theme setup needed.)
    cli(["task", "new", "Kanban foundation", "--status", "todo", "--theme", "web-ui", "--release", "3"]); // BRD-0001
    cli(["task", "new", "Smurf herder", "--status", "idea"]); // BRD-0002
    cli(["task", "new", "Serve loop hardening", "--status", "doing"]); // BRD-0003
    cli(["task", "new", "Old registry cleanup", "--status", "done"]); // BRD-0004
    cli(["task", "new", "Abandoned spike", "--status", "canceled"]); // BRD-0005
    // BRD-0001 is blocked by BRD-0003; BRD-0002 carries TWO open questions.
    cli(["task", "BRD-0001", "link", "add", "blocked-by", "BRD-0003"]);
    cli(
      ["task", "BRD-0002", "question", "add"],
      {
        input: [
          JSON.stringify({ question: "Who smurfs the smurfs?", suggestions: [] }),
          JSON.stringify({ question: "Where is the village?", suggestions: [] }),
        ].join("\n"),
      },
    );

    // TCK-0041 fixture: priorities for the ordering/chip surface. BRD-0002
    // carries urgent through the whole serial flow; BRD-0003's low pairs
    // with the (unset) BRD-0001 in `doing` for the order assertions.
    cli(["task", "BRD-0002", "priority", "urgent"]);
    cli(["task", "BRD-0003", "priority", "low"]);

    server = spawn(bin, ["serve", "--port", String(port), "--no-open"], {
      cwd: project,
      env: { ...process.env, HOME: home, TICKET_SPA_DIR: dist },
      stdio: ["ignore", "pipe", "pipe"],
    });
    // Drain both pipes: a full buffer would wedge the server.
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

  test("badges render from the fixture: blocked indicator + 2Q", async ({ page }) => {
    await page.goto(`${base}/BRD`);
    const blockedCard = page.locator('[data-id="BRD-0001"]');
    await expect(blockedCard).toBeVisible();
    await expect(blockedCard.locator('[data-testid="blocked-indicator"]')).toBeVisible();
    const questions = page.locator('[data-id="BRD-0002"] [data-testid="open-questions-badge"]');
    await expect(questions).toHaveText("2Q");
    // The unblocked, question-free card shows neither badge.
    await expect(page.locator('[data-id="BRD-0003"] [data-testid="blocked-indicator"]')).toHaveCount(0);
    await expect(page.locator('[data-id="BRD-0003"] [data-testid="open-questions-badge"]')).toHaveCount(0);
  });

  test("closed group: collapsed by default, expands, persists across reload", async ({ page }) => {
    await page.goto(`${base}/BRD`);
    const toggle = page.getByTestId("closed-toggle");
    await expect(toggle).toHaveText(/closed \(2\)/);
    await expect(page.locator('[data-status="done"]')).toHaveCount(0);
    await toggle.click();
    await expect(page.locator('[data-status="done"] [data-id="BRD-0004"]')).toBeVisible();
    await expect(page.locator('[data-status="canceled"] [data-id="BRD-0005"]')).toBeVisible();
    await page.reload();
    await expect(page.locator('[data-status="done"] [data-id="BRD-0004"]')).toBeVisible();
    // Collapse again (leaves a clean state + proves the toggle round-trips).
    await page.getByTestId("closed-toggle").click();
    await expect(page.locator('[data-status="done"]')).toHaveCount(0);
    await page.evaluate(() => localStorage.clear());
  });

  test("pointer drag moves the card; the status survives reload", async ({ page }) => {
    await page.goto(`${base}/BRD`);
    const card = page.locator('[data-id="BRD-0002"]');
    const target = page.locator('[data-status="todo"]');
    await expect(card).toBeVisible();
    const from = await card.boundingBox();
    const to = await target.boundingBox();
    if (!from || !to) throw new Error("missing card or column box");
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    // Steps matter: the DnD threshold is 5px and the ghost follows the
    // pointer via elementFromPoint — one hop per frame like a real drag.
    await page.mouse.move(to.x + to.width / 2, to.y + 24, { steps: 12 });
    await page.mouse.up();

    await expect(page.locator('[data-status="todo"] [data-id="BRD-0002"]')).toBeVisible();
    await page.reload();
    await expect(page.locator('[data-status="todo"] [data-id="BRD-0002"]')).toBeVisible();
    await expect(page.locator('[data-status="idea"] [data-id="BRD-0002"]')).toHaveCount(0);
  });

  // TCK-0039: TicketCard's scoped `.card.svelte-x { position: relative }`
  // (0-2-0) beats Board's unscoped `.drag-ghost { position: fixed }`
  // (0-1-0), so the ghost must get its positioning INLINE — under relative
  // the left/top offsets drift away from the pointer and the column
  // scroller clips them. Regression: mid-drag, the ghost's computed
  // position is `fixed` and its box sits exactly at pointer − grab offset.
  // Cancel path (Escape) is asserted state-neutral so tests stay orderable.
  test("drag ghost tracks the pointer (inline fixed); Escape cancels without leftovers", async ({
    page,
  }) => {
    await page.goto(`${base}/BRD`);
    const card = page.locator('[data-id="BRD-0002"]');
    await expect(card).toBeVisible();
    const from = await card.boundingBox();
    if (!from) throw new Error("missing card box");
    const startX = from.x + from.width / 2;
    const startY = from.y + from.height / 2;
    await page.mouse.move(startX, startY);
    await page.mouse.down();
    await page.mouse.move(startX + 8, startY + 8); // cross the 5px threshold
    const dragTo = { x: startX + 120, y: startY + 140 };
    await page.mouse.move(dragTo.x, dragTo.y);

    const mid = await page.evaluate(() => {
      const ghost = document.querySelector<HTMLElement>(".drag-ghost");
      if (!ghost) return null;
      const r = ghost.getBoundingClientRect();
      return {
        position: getComputedStyle(ghost).position,
        width: r.width,
        x: r.x,
        y: r.y,
      };
    });
    expect(mid).not.toBeNull();
    expect(mid!.position).toBe("fixed");
    expect(Math.abs(mid!.x - (dragTo.x - from.width / 2))).toBeLessThan(1.5);
    expect(Math.abs(mid!.y - (dragTo.y - from.height / 2))).toBeLessThan(1.5);
    expect(Math.abs(mid!.width - from.width)).toBeLessThan(1.5);

    await page.keyboard.press("Escape");
    await expect(page.locator(".drag-ghost")).toHaveCount(0);
    // No imperative inline styles left behind: under the restored
    // `.card { position: relative }` a stray left/top would displace the
    // dropped card's paint from its slot.
    const after = await card.evaluate((el) => ({
      cssText: el.style.cssText,
      position: getComputedStyle(el).position,
    }));
    expect(after.cssText).toBe("");
    expect(after.position).toBe("relative");
    await expect(page.locator('[data-status="todo"] [data-id="BRD-0002"]')).toBeVisible();
  });

  test("a completed drop clears the card's inline drag styles (no slot displacement)", async ({
    page,
  }) => {
    await page.goto(`${base}/BRD`);
    const card = page.locator('[data-id="BRD-0002"]');
    await expect(card).toBeVisible();
    const from = await card.boundingBox();
    if (!from) throw new Error("missing card box");
    const startX = from.x + from.width / 2;
    const startY = from.y + from.height / 2;
    await page.mouse.move(startX, startY);
    await page.mouse.down();
    await page.mouse.move(startX + 120, startY + 140, { steps: 6 });
    // Drop back onto the origin column: onDragEnd still runs its cleanup,
    // while `over === from` keeps the fixture state untouched.
    await page.mouse.move(startX, startY, { steps: 6 });
    await page.mouse.up();

    const after = await card.evaluate((el) => ({
      cssText: el.style.cssText,
      position: getComputedStyle(el).position,
    }));
    expect(after.cssText).toBe("");
    expect(after.position).toBe("relative");
    await expect(page.locator('[data-status="todo"] [data-id="BRD-0002"]')).toBeVisible();
  });

  test("a failed PATCH (mocked 422) reverts the card and toasts the message", async ({ page }) => {
    await page.goto(`${base}/BRD`);
    await page.route("**/api/tasks/BRD-0003", (route) =>
      route.fulfill({
        status: 422,
        contentType: "application/json",
        body: JSON.stringify({
          ok: false,
          error: {
            code: "invalid",
            message: 'invalid status "wat": must be one of idea|backlog|todo|doing|done|canceled',
            details: null,
          },
        }),
      }),
    );
    const card = page.locator('[data-id="BRD-0003"]');
    const target = page.locator('[data-status="todo"]');
    const from = await card.boundingBox();
    const to = await target.boundingBox();
    if (!from || !to) throw new Error("missing card or column box");
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    await page.mouse.move(to.x + to.width / 2, to.y + 24, { steps: 12 });
    await page.mouse.up();

    // Reverted: the card never left `doing`.
    await expect(page.locator('[data-status="doing"] [data-id="BRD-0003"]')).toBeVisible();
    await expect(page.locator('[data-status="todo"] [data-id="BRD-0003"]')).toHaveCount(0);
    await expect(page.getByTestId("board-toast")).toContainText("invalid status");
    await page.unroute("**/api/tasks/BRD-0003");
  });

  test("keyboard menu move (no pointer): Move to… sets the status", async ({ page }) => {
    await page.goto(`${base}/BRD`);
    const menu = page.locator('[data-id="BRD-0001"] [data-testid="card-menu-button"]');
    await menu.focus();
    await menu.press("Enter"); // open the kebab menu (keyboard activation)
    const move = page.getByTestId("card-menu-move");
    await expect(move).toBeVisible();
    await move.press("Enter"); // into the Move-to page
    // The flip keeps focus INSIDE the menu (a11y): the back button is
    // focused — not <body> — so arrows reach the statuses with no pointer
    // and no Tab recovery. BRD-0001 is todo (disabled item), so two
    // ArrowDowns land on backlog.
    await expect(page.getByTestId("card-menu-back")).toBeFocused();
    await page.keyboard.press("ArrowDown"); // back -> idea
    await page.keyboard.press("ArrowDown"); // idea -> backlog
    await page.keyboard.press("Enter");
    await expect(page.locator('[data-status="backlog"] [data-id="BRD-0001"]')).toBeVisible();
    await page.reload();
    await expect(page.locator('[data-status="backlog"] [data-id="BRD-0001"]')).toBeVisible();
  });

  test("two boards in two tabs + one CLI move -> both update within ~1s", async ({ page, browser }) => {
    const context2 = await browser.newContext();
    const page2 = await context2.newPage();
    try {
      await page.goto(`${base}/BRD`);
      await page2.goto(`${base}/BRD`);
      await expect(page.locator('[data-status="backlog"] [data-id="BRD-0001"]')).toBeVisible();
      await expect(page2.locator('[data-status="backlog"] [data-id="BRD-0001"]')).toBeVisible();

      // A CLI subprocess moves the ticket (the SSE contract: the server
      // pushes a `task` event; both tabs refetch their lists).
      const started = Date.now();
      cli(["task", "BRD-0001", "move", "doing"]);
      const inColumn = async (target: typeof page) =>
        (await target.locator('[data-status="doing"] [data-id="BRD-0001"]').count()) > 0;
      await expect(async () => {
        if (!(await inColumn(page))) throw new Error("tab 1 not updated");
      }).toPass({ timeout: 4000 });
      const tab1Ms = Date.now() - started;
      await expect(async () => {
        if (!(await inColumn(page2))) throw new Error("tab 2 not updated");
      }).toPass({ timeout: 4000 });
      const tab2Ms = Date.now() - started;
      // The acceptance's ~1s budget, with slack for a loaded machine —
      // SSE push lands in tens of ms locally; 4s is only the poll cap.
      expect(tab1Ms, `tab 1 took ${tab1Ms}ms`).toBeLessThanOrEqual(1500);
      expect(tab2Ms, `tab 2 took ${tab2Ms}ms`).toBeLessThanOrEqual(1500);
    } finally {
      await context2.close();
    }
  });

  // TCK-0051: the filters' URL contract — a set filter survives a reload
  // (the URL is the state) and a deep link filters on first paint. Both
  // end cleared: state-neutral for the serial flow after them.
  test("a set filter rides the URL and survives a reload", async ({ page }) => {
    await page.goto(`${base}/BRD`);
    await expect(page.locator('[data-id="BRD-0001"]')).toBeVisible();
    await page.getByTestId("filter-theme").selectOption("web-ui");
    await expect(page.locator('[data-id="BRD-0002"]')).toHaveCount(0); // unthemed: filtered away
    await expect(page).toHaveURL(/\?theme=web-ui$/);
    await page.reload();
    await expect(page.getByTestId("filter-theme")).toHaveValue("web-ui"); // restored on mount
    await expect(page.locator('[data-id="BRD-0002"]')).toHaveCount(0);
    await expect(page.locator('[data-id="BRD-0001"]')).toBeVisible();
    await page.getByTestId("filter-clear").click();
    await expect(page.locator('[data-id="BRD-0002"]')).toBeVisible();
    await expect(page).toHaveURL(/\/BRD$/);
  });

  test("a deep link filters on first paint (?theme=web-ui)", async ({ page }) => {
    await page.goto(`${base}/BRD?theme=web-ui`);
    await expect(page.locator('[data-id="BRD-0001"]')).toBeVisible(); // the only themed card
    await expect(page.locator('[data-id="BRD-0002"]')).toHaveCount(0);
    await expect(page.locator('[data-id="BRD-0003"]')).toHaveCount(0);
    await page.getByTestId("filter-clear").click();
    await expect(page.locator('[data-id="BRD-0002"]')).toBeVisible();
  });

  test("columns order by priority by default; the toggle flips to created and persists", async ({
    page,
  }) => {
    await page.goto(`${base}/BRD`);
    const doingIds = () =>
      page
        .locator('[data-status="doing"] [data-testid="ticket-card"]')
        .evaluateAll((els) => els.map((el) => el.getAttribute("data-id")));
    // Fresh context → the default sort is priority: BRD-0003 (low) leads
    // BRD-0001 (none) in doing.
    await expect(page.locator('[data-status="doing"] [data-id="BRD-0003"]')).toBeVisible();
    expect(await doingIds()).toEqual(["BRD-0003", "BRD-0001"]);
    // The chip surface: a set priority wears its word; none renders nothing.
    await expect(page.locator('[data-id="BRD-0003"] [data-testid="priority-chip"]')).toHaveText("low");
    await expect(page.locator('[data-id="BRD-0003"] [data-testid="priority-chip"]')).toHaveAttribute(
      "title",
      "priority: low",
    );
    await expect(page.locator('[data-id="BRD-0001"] [data-testid="priority-chip"]')).toHaveCount(0);

    // Flip to created: server num order returns.
    await page.getByTestId("sort-select").selectOption("created");
    expect(await doingIds()).toEqual(["BRD-0001", "BRD-0003"]);
    // TCK-0051: the non-default sort is shareable via the URL.
    await expect(page).toHaveURL(/\?sort=created$/);
    // The choice persists across reload (localStorage, per project).
    await page.reload();
    expect(await doingIds()).toEqual(["BRD-0001", "BRD-0003"]);
    // The URL rode along: the reload re-seeded the sort from `?sort=created`.
    await expect(page).toHaveURL(/\?sort=created$/);
    // And back to priority (leaves the default state behind) — the param
    // goes with it: absence IS the default.
    await page.getByTestId("sort-select").selectOption("priority");
    expect(await doingIds()).toEqual(["BRD-0003", "BRD-0001"]);
    await expect(page).toHaveURL(/\/BRD$/);
    await page.evaluate(() => localStorage.clear());
  });

  test("detail sidebar priority select PATCHes the ticket and the board chip follows", async ({
    page,
    request,
  }) => {
    await page.goto(`${base}/BRD/t/BRD-0002`);
    const select = page.getByTestId("meta-priority");
    await expect(select).toHaveValue("urgent");
    await select.selectOption("high");
    // The PATCH landed server-side…
    await expect
      .poll(async () => (await (await request.get(`${base}/api/tasks/BRD-0002`)).json()).data.ticket.priority)
      .toBe("high");
    // …and the board renders the word on the card.
    await page.goto(`${base}/BRD`);
    await expect(page.locator('[data-id="BRD-0002"] [data-testid="priority-chip"]')).toHaveText("high");
    await expect(page.locator('[data-id="BRD-0002"] [data-testid="priority-chip"]')).toHaveAttribute(
      "title",
      "priority: high",
    );
    // Restore the fixture word (state-neutral for anything after).
    await page.goto(`${base}/BRD/t/BRD-0002`);
    await page.getByTestId("meta-priority").selectOption("urgent");
    await expect
      .poll(async () => (await (await request.get(`${base}/api/tasks/BRD-0002`)).json()).data.ticket.priority)
      .toBe("urgent");
  });

  // TCK-0045: the old absolute-positioned dropdown was clipped flush at
  // the column-body scroller's edge (only ~3 of 7 rows reachable on the
  // last card) and focusing its first item auto-scrolled the column
  // (scrollTop 0 -> 79 — the whole column jumped). Regression: the menu is
  // inline-fixed, every item is hit-testable where it paints, opening it
  // scrolls nothing, and any scroll closes it.
  test("card menu escapes the column scroller: fixed, fully visible, no jump, closes on scroll (TCK-0045)", async ({
    page,
  }) => {
    await page.goto(`${base}/BRD`);
    // BRD-0001 is the LAST card in `doing` at this point of the serial
    // flow (priority sort: [BRD-0003, BRD-0001]) — the worst case the
    // ticket reported.
    const kebab = page.locator('[data-id="BRD-0001"] [data-testid="card-menu-button"]');
    await kebab.click();
    await page.getByTestId("card-menu-move").click();
    await expect(page.getByTestId("card-menu")).toBeVisible();

    const checks = await page.evaluate(() => {
      const menu = document.querySelector('[data-testid="card-menu"]');
      const body = menu?.closest(".body");
      if (!menu || !body) return null;
      const items = [...menu.querySelectorAll<HTMLElement>("[data-menu-item]")];
      // A clipped item paints nothing at its center — elementFromPoint
      // returns whatever covers that spot instead of the item itself.
      const hit = items.map((item) => {
        const r = item.getBoundingClientRect();
        const at = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
        return item.contains(at);
      });
      // TCK-0069: the menu content is a bits-ui DropdownMenu — the fixed
      // positioning that escapes the scrollers lives on bits' floating
      // WRAPPER around the content now (the content itself must stay in
      // flow for bits to measure it). Same layer, same escape.
      const fixedLayer = menu.closest("[data-bits-floating-content-wrapper]") ?? menu;
      return {
        position: getComputedStyle(fixedLayer).position,
        itemCount: items.length,
        allHitTestable: hit.every(Boolean),
        bodyScrollTop: body.scrollTop,
      };
    });
    expect(checks).not.toBeNull();
    expect(checks!.position).toBe("fixed");
    expect(checks!.itemCount).toBe(7); // back + six statuses
    expect(checks!.allHitTestable, "every menu row is reachable where it paints").toBe(true);
    expect(checks!.bodyScrollTop, "opening the menu must not scroll the column").toBe(0);

    // Any scroll closes the anchored menu (it must not float over the
    // wrong card). This fixture's column is too short to really scroll,
    // so the event is dispatched on the scroller itself — the window
    // CAPTURE listener is what hears real non-bubbling scroll events.
    await page.evaluate(() => {
      document.querySelector('[data-testid="card-menu"]')?.closest(".body")?.dispatchEvent(new Event("scroll"));
    });
    await expect(page.getByTestId("card-menu")).toHaveCount(0);

    // Short viewport: below no longer fits, so the menu FLIPS above the
    // kebab and stays fully inside the viewport.
    await page.setViewportSize({ width: 1280, height: 400 });
    await kebab.click();
    await page.getByTestId("card-menu-move").click();
    await expect(page.getByTestId("card-menu")).toBeVisible();
    const flip = await page.evaluate(() => {
      const menu = document.querySelector<HTMLElement>('[data-testid="card-menu"]');
      // Scope to the SAME card the kebab clicked (querySelector alone would
      // grab the first card in the column and "prove" the menu misplaced).
      const kebabEl = document
        .querySelector<HTMLElement>('[data-id="BRD-0001"]')
        ?.querySelector<HTMLElement>('[data-testid="card-menu-button"]');
      if (!menu || !kebabEl) return null;
      const m = menu.getBoundingClientRect();
      const k = kebabEl.getBoundingClientRect();
      return { top: m.top, bottom: m.bottom, kebabTop: k.top, vh: window.innerHeight };
    });
    expect(flip).not.toBeNull();
    expect(flip!.top).toBeGreaterThanOrEqual(0);
    expect(flip!.bottom).toBeLessThanOrEqual(flip!.vh);
    expect(flip!.bottom).toBeLessThanOrEqual(flip!.kebabTop); // it flipped ABOVE
  });

  // TCK-0049: the placeholder promises "Enter to create", but submission
  // rode only on implicit form submission, which the automated keyboard
  // path never triggered. These run LAST in the serial flow (they mint
  // BRD-0006); the API probes pin the server-side side effects, not just
  // the DOM.
  test("composer Enter creates the ticket: card lands on the board, exactly one POST (TCK-0049)", async ({
    page,
    request,
  }) => {
    await page.goto(`${base}/BRD`);
    await page.getByTestId("nav-new-ticket").click();
    const title = page.getByTestId("composer-title");
    await expect(title).toBeFocused(); // the composer IS intent — typing starts immediately
    // TCK-0053 ride-along: the switcher's registry count goes stale exactly
    // here (the ticket's birth is what it must track). The fixture registry
    // holds the single BRD project at 5 tickets; target the counted option
    // (the loading placeholder reads bare "BRD", no `·`).
    const brdOption = page.getByTestId("project-switcher").locator("option", { hasText: "·" });
    await expect(brdOption).toHaveText(/BRD · 5/);
    await title.fill("Composer-born ticket");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("ticket-composer")).toHaveCount(0);
    await expect(page.locator('[data-status="todo"] [data-id="BRD-0006"]')).toBeVisible();
    // The create's SSE push refetches /api/projects, so the switcher bumps
    // to 6 with no reload (~1s SSE budget; the two-tab test's 1500ms slack).
    await expect(brdOption).toHaveText(/BRD · 6/, { timeout: 1500 });
    // Exactly ONE ticket: the explicit keydown submit must suppress the
    // form's implicit Enter submission, or BRD-0007 would be minted too.
    await expect
      .poll(async () => {
        const body = await (await request.get(`${base}/api/tasks?q=Composer-born`)).json();
        return body.data.rows.map((row: { id: string }) => row.id);
      })
      .toEqual(["BRD-0006"]);
    // TCK-0052 ride-along: the composer-born ticket is title-only — the
    // exact fresh-ticket shape — so its detail shows the invitation, and
    // the zero-count chips stay home (direct URL: deterministic, no
    // card-click ambiguity).
    await page.goto(`${base}/BRD/t/BRD-0006`);
    await expect(page.getByTestId("editor-empty")).toBeVisible();
    await expect(page.getByTestId("open-comments-count")).toHaveCount(0);
    await expect(page.getByTestId("open-questions-count")).toHaveCount(0);
  });

  test("composer Escape cancels: the composer closes and nothing is created (TCK-0049)", async ({
    page,
    request,
  }) => {
    await page.goto(`${base}/BRD`);
    await page.getByTestId("nav-new-ticket").click();
    const title = page.getByTestId("composer-title");
    await expect(title).toBeFocused();
    await title.fill("Ghostly");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("ticket-composer")).toHaveCount(0);
    await expect
      .poll(async () => (await (await request.get(`${base}/api/tasks?q=Ghostly`)).json()).data.rows)
      .toHaveLength(0);
  });

  test("composer Enter on an empty title stays open and creates nothing (TCK-0049)", async ({
    page,
    request,
  }) => {
    await page.goto(`${base}/BRD`);
    await page.getByTestId("nav-new-ticket").click();
    const title = page.getByTestId("composer-title");
    await expect(title).toBeFocused();
    const openTotal = async () =>
      (await (await request.get(`${base}/api/tasks`)).json()).data.total as number;
    const before = await openTotal();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("ticket-composer")).toBeVisible(); // stays for input
    await expect.poll(openTotal).toBe(before); // and the server saw nothing
  });

  // TCK-0059: the grouping lens. Runs LAST in the serial flow (after the
  // composer tests minted BRD-0006), where the fixture's end-state is
  // known: todo holds the two unthemed cards (BRD-0002, BRD-0006), doing
  // holds BRD-0001 (theme web-ui, release 3) + the unthemed BRD-0003 —
  // so `?group=theme` puts a `Web UI (1)` section beside `no theme (1)`
  // in doing. Ends state-neutral: BRD-0006 back in todo, lens at none.
  test("group lens: headers + counts, URL contract, drag lands in its group (TCK-0059)", async ({
    page,
  }) => {
    await page.goto(`${base}/BRD?group=theme`);
    const todo = page.locator('[data-status="todo"]');
    await expect(todo.locator('[data-id="BRD-0006"]')).toBeVisible();
    // Deep link groups on first paint: todo is all-ungrouped here.
    await expect(todo.locator('[data-group=""] .gname')).toHaveText("no theme");
    await expect(todo.locator('[data-group=""] .count')).toHaveText("2");
    await expect(todo.locator('[data-group="web-ui"]')).toHaveCount(0);
    // doing: one themed card beside one unthemed one — themed first.
    const doing = page.locator('[data-status="doing"]');
    await expect(doing.locator('[data-group="web-ui"] .gname')).toHaveText("Web UI");
    await expect(doing.locator('[data-group="web-ui"] .count')).toHaveText("1");
    await expect(doing.locator('[data-group=""] .count')).toHaveText("1");
    const keys = await doing
      .locator("[data-group]")
      .evaluateAll((els) => els.map((el) => el.getAttribute("data-group")));
    expect(keys).toEqual(["web-ui", ""]); // ungrouped tail last

    // URL contract: the select serializes the lens, reload persists it,
    // none strips the param (absence IS the default).
    await page.getByTestId("group-select").selectOption("release");
    await expect(page).toHaveURL(/\?group=release$/);
    await expect(doing.locator('[data-group="3"] .gname')).toHaveText("R3");
    await page.reload();
    await expect(page.getByTestId("group-select")).toHaveValue("release");
    await expect(page.locator('[data-status="doing"] [data-group="3"] .gname')).toHaveText("R3");
    await page.getByTestId("group-select").selectOption("none");
    await expect(page).toHaveURL(/\/BRD$/);
    await expect(page.locator("[data-group]")).toHaveCount(0);

    // DnD under grouping: drop targets stay the status columns; the card
    // lands in the matching section of the target column.
    await page.getByTestId("group-select").selectOption("theme");
    await expect(page).toHaveURL(/\?group=theme$/);
    const card = page.locator('[data-status="todo"] [data-group=""] [data-id="BRD-0006"]');
    const backlog = page.locator('[data-status="backlog"]');
    const from = await card.boundingBox();
    const to = await backlog.boundingBox();
    if (!from || !to) throw new Error("missing card or column box");
    await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
    await page.mouse.down();
    // Steps matter: the DnD threshold is 5px and the ghost follows the
    // pointer via elementFromPoint — one hop per frame like a real drag.
    await page.mouse.move(to.x + to.width / 2, to.y + 40, { steps: 12 });
    await page.mouse.up();
    await expect(page.locator('[data-status="backlog"] [data-group=""] [data-id="BRD-0006"]')).toBeVisible();

    // State-neutral tail: BRD-0006 back in todo, lens off, param gone.
    await cli(["task", "BRD-0006", "move", "todo"]);
    await expect(todo.locator('[data-id="BRD-0006"]')).toBeVisible();
    await page.getByTestId("group-select").selectOption("none");
    await expect(page).toHaveURL(/\/BRD$/);
  });

  // TCK-0058: multi-select + bulk actions. Runs LAST in the serial flow
  // (after the group-lens test): seeds BRD-0007..0009 into todo, x-sweeps
  // the first three cards, bulk-moves them to doing, then checks the
  // Escape contract and the help sheet. Ends state-shifted (three extra
  // doing cards) — nothing follows it.
  test("multi-select: x sweeps, bulk status moves all selected, Esc clears (TCK-0058)", async ({
    page,
  }) => {
    await page.goto(`${base}/BRD`);
    cli(["task", "new", "Bulk one", "--status", "todo"]); // BRD-0007
    cli(["task", "new", "Bulk two", "--status", "todo"]); // BRD-0008
    cli(["task", "new", "Bulk three", "--status", "todo"]); // BRD-0009
    // SSE settle: the freshly seeded cards ride the tasks refetch.
    await expect(page.locator('[data-status="todo"] [data-id="BRD-0009"]')).toBeVisible({
      timeout: 4000,
    });

    // Todo at this point (priority sort): BRD-0002 (urgent) first, then
    // the none-priority cards by num (BRD-0006, 0007, 0008, 0009). j
    // rests on the first card; each x adds it to the bulk set and
    // advances the cursor.
    await page.keyboard.press("j");
    await expect(page.locator('[data-id="BRD-0002"].selected')).toBeVisible();
    await page.keyboard.press("x");
    await page.keyboard.press("x");
    await page.keyboard.press("x");
    const bar = page.getByTestId("bulk-bar");
    await expect(bar).toBeVisible(); // above one pick
    await expect(page.getByTestId("bulk-count")).toHaveText("3 selected");
    await expect(page.locator('[data-id="BRD-0002"].picked')).toBeVisible();
    await expect(page.locator('[data-id="BRD-0006"].picked')).toBeVisible();
    await expect(page.locator('[data-id="BRD-0007"].picked')).toBeVisible();

    // Bulk move: key 4 = doing — one PATCH per selected card; the poll
    // rides the same SSE settle idiom as the two-tab test above.
    await page.keyboard.press("4");
    await expect(async () => {
      for (const id of ["BRD-0002", "BRD-0006", "BRD-0007"]) {
        if ((await page.locator(`[data-status="doing"] [data-id="${id}"]`).count()) === 0) {
          throw new Error(`${id} not in doing yet`);
        }
      }
    }).toPass({ timeout: 4000 });
    // Success clears the selection (and the bar with it); the doing
    // column's count chip reflects the three arrivals.
    await expect(bar).toHaveCount(0);
    await expect(page.locator('[data-status="doing"] h2 .count')).toHaveText("5");

    // Escape hides a live bar: re-select two cards first. The cursor
    // rested on BRD-0008 after the sweep; x adds it, x adds BRD-0009
    // (the bar appears only above one pick, so it takes both).
    await page.keyboard.press("x");
    await page.keyboard.press("x");
    await expect(page.getByTestId("bulk-bar")).toBeVisible();
    await expect(page.getByTestId("bulk-count")).toHaveText("2 selected");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("bulk-bar")).toHaveCount(0);
    await expect(page.locator(".card.picked")).toHaveCount(0);

    // The help sheet documents the new keys.
    await page.keyboard.press("?");
    const sheet = page.getByTestId("shortcut-help");
    await expect(sheet).toBeVisible();
    await expect(sheet).toContainText("bulk selection");
    await expect(sheet).toContainText("shift j / k");
  });
});
