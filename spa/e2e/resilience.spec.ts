// Resilience smokes (TCK-wjqn) against a REAL spawned `ticket serve`
// (hermetic `useProject`, e2e/fixture.ts): the failure paths no other
// spec walks end to end.
//
//  - bulk theme + release: the bulk bar's non-status verbs (there is no
//    bulk delete), CLI-confirmed on both tickets.
//  - server restart: the stream drops → `feed-paused`; a CLI move made
//    while the feed is down lands without a reload once the 3 s retry
//    reconnects (Last-Event-ID → ring miss → `gap` → refetch), and the
//    banner clears.
//  - failed write → recovery: an aborted PATCH toasts and reverts; the
//    NEXT write on the same ticket succeeds (no offline queue exists —
//    lib/writeQueue.ts only serializes, a failure never blocks it).
//  - unknown-id deep link: `detail-error` inside an intact shell. (The
//    soft-deleted deep link is TCK-c04z — no product behavior to pin yet.)
//  - live project switch: the old project's event stream closes, the new
//    one's opens, and an event in the old project reaches no request of
//    the new view.
//
// Serial over one project (the second, RSB, shares the world's registry
// for the switch). Selector-free: getByTestId + e2e/helpers.ts. No fixed
// waits — the restart path's only clock is the feed's own 3 s retry, so
// its expects get 10 s.

import { join } from "node:path";
import { expect, test, type Request } from "@playwright/test";
import { settle, useProject } from "./fixture.ts";
import { card, column, expectProject, sseProbe, switchProject } from "./helpers.ts";

/** The feed retries after 3 s (events/feed.svelte.ts): room for a retry
 * that lands just after a slow restart, on a loaded machine. */
const RECONNECT = { timeout: 10_000 };

test.describe.configure({ mode: "serial" });

test.describe("resilience (spawned server, hermetic temp project)", () => {
  const p = useProject("RES", () => {
    cli(["task", "new", "Bulk one", "--status", "todo"]); // RES-0001
    cli(["task", "new", "Bulk two", "--status", "todo"]); // RES-0002
    // The release holder: the bulk bar offers releases seen on the board.
    cli(["task", "new", "Restart rider", "--status", "doing", "--release", "7"]); // RES-0003
    // A second project in the SAME registry, for the live switch.
    const other = join(p.world, "projb");
    cliRaw(["init", "RSB", "--path", other]);
    cli(["task", "new", "Other project card", "--status", "todo"], { cwd: other }); // RSB-0001
  });
  const { cli, cliRaw, r } = p;

  const show = (id: string): { status: string; theme: string | null; release: number | null } =>
    (JSON.parse(cli(["task", id], { json: true })) as { data: { ticket: { status: string; theme: string | null; release: number | null } } })
      .data.ticket;

  test("bulk theme + bulk release apply to every selected card", async ({ page }) => {
    await page.goto(`${p.base}/RES`);
    await expect(card(column(page, "todo"), r("RES-0001"))).toBeVisible();
    await expect(card(column(page, "doing"), r("RES-0003"))).toBeVisible();

    // idea/backlog are empty: j rests on todo's first card; x x picks two.
    const pickBoth = async (): Promise<void> => {
      await expect(card(column(page, "todo"), r("RES-0002"))).toBeVisible(); // rows loaded
      await page.keyboard.press("j");
      await page.keyboard.press("x");
      await page.keyboard.press("x");
      await expect(page.getByTestId("bulk-count")).toHaveText("2 selected");
      await expect(card(page, r("RES-0001"))).toHaveAttribute("data-picked", "true");
      await expect(card(page, r("RES-0002"))).toHaveAttribute("data-picked", "true");
    };

    await pickBoth();
    await page.getByTestId("bulk-theme").selectOption("web-ui");
    // Success clears the selection (the bar goes with it) and toasts.
    await expect(page.getByTestId("bulk-bar")).toHaveCount(0);
    await expect(page.getByTestId("board-toast")).toContainText("set theme web-ui on 2");

    await page.reload(); // a fresh cursor for the second sweep
    await pickBoth();
    await page.getByTestId("bulk-release").selectOption("7");
    await expect(page.getByTestId("bulk-bar")).toHaveCount(0);
    await expect(page.getByTestId("board-toast")).toContainText("set release R7 on 2");

    for (const id of ["RES-0001", "RES-0002"]) {
      expect(show(id)).toMatchObject({ theme: "web-ui", release: 7, status: "todo" });
    }
  });

  test("server restart: feed-paused shows, a CLI move made meanwhile lands without a reload", async ({ page }) => {
    await page.goto(`${p.base}/RES`);
    await expect(card(column(page, "doing"), r("RES-0003"))).toBeVisible();
    // The live path first: a CLI move pushed over the open stream. It also
    // gives the page a real event id to resume from (a project that never
    // allocated one resumes from id 0, which the server cannot date).
    cli(["task", "RES-0003", "move", "todo"]);
    await expect(card(column(page, "todo"), r("RES-0003"))).toBeVisible();
    await page.evaluate(() => ((window as unknown as { __sameDoc: boolean }).__sameDoc = true));
    const paused = page.getByTestId("feed-paused");
    await expect(paused).toHaveCount(0);

    // The stream ends with the old server: the banner shows while the
    // feed waits out its retry (watched from before the stop, so even a
    // slow respawn cannot slip a reconnect past the assertion).
    await Promise.all([expect(paused).toBeVisible(RECONNECT), p.restart()]);
    // The respawned server is up but the page has not reconnected yet:
    // nothing pushes this move to it — only the resume can.
    cli(["task", "RES-0003", "move", "backlog"]);

    await expect(card(column(page, "backlog"), r("RES-0003"))).toBeVisible(RECONNECT);
    await expect(paused).toBeHidden(RECONNECT);
    expect(await page.evaluate(() => (window as unknown as { __sameDoc?: boolean }).__sameDoc)).toBe(true);
  });

  test("failed write: toast + revert; the next write on the same ticket succeeds", async ({ page }) => {
    const id = r("RES-0003");
    await page.goto(`${p.base}/RES/t/${id}`);
    const status = page.getByTestId("header-status");
    await expect(status).toHaveValue("backlog");

    const pattern = `**/api/projects/*/tasks/${id}`;
    let aborted = 0;
    await page.route(pattern, async (route) => {
      if (route.request().method() !== "PATCH") return route.continue();
      aborted += 1;
      return route.abort("internetdisconnected");
    });
    await status.selectOption("todo");
    await expect(page.getByTestId("editor-toast").first()).toBeVisible();
    await expect(status).toHaveValue("backlog"); // snapped back
    expect(aborted).toBe(1);
    expect(show(id).status).toBe("backlog"); // nothing was written

    await page.unroute(pattern);
    await status.selectOption("todo");
    await expect(status).toHaveValue("todo");
    await expect.poll(() => show(id).status).toBe("todo");
  });

  test("unknown-id deep link: detail-error inside an intact shell", async ({ page }) => {
    await page.goto(`${p.base}/RES/t/RES-zzzz`);
    await expect(page.getByTestId("detail-error")).toBeVisible();
    await expectProject(page, "RES");
    await expect(page.getByTestId("nav-board")).toBeVisible();
    await page.getByTestId("nav-board").click();
    await expect(card(page, r("RES-0001"))).toBeVisible();
  });

  test("live project switch: A's stream closes, B's opens, A's events reach nothing in B", async ({ page }) => {
    const streams: Array<{ project: string; ended: boolean }> = [];
    const byRequest = new Map<Request, { project: string; ended: boolean }>();
    const apiCalls: string[] = [];
    page.on("request", (request) => {
      const path = new URL(request.url()).pathname;
      const stream = /^\/api\/projects\/([^/]+)\/events$/.exec(path);
      if (stream) {
        const entry = { project: stream[1]!, ended: false };
        streams.push(entry);
        byRequest.set(request, entry);
      } else if (path.startsWith("/api/") && path !== "/api/health") {
        apiCalls.push(path);
      }
    });
    const end = (request: Request): void => {
      const entry = byRequest.get(request);
      if (entry) entry.ended = true;
    };
    page.on("requestfinished", end);
    page.on("requestfailed", end);
    // RSB's first look at its changes starts the reader's mark, which RSB's
    // stream announces (TCK-sscm): a refetch of its own, up to a watcher tick
    // later. So that look comes before anybody follows RSB.
    expect((await fetch(`${p.base}/api/projects/RSB/changes`)).ok).toBe(true);

    const live = (project: string) => streams.filter((s) => s.project === project && !s.ended).length;

    await page.goto(`${p.base}/RES`);
    await expect(card(page, r("RES-0001"))).toBeVisible();
    await expect.poll(() => live("RES")).toBe(1);

    await switchProject(page, "RSB");
    await expect(page).toHaveURL(`${p.base}/RSB/board`);
    await expect(card(page, r("RSB-0001"))).toBeVisible();
    await expect.poll(() => live("RES")).toBe(0);
    await expect.poll(() => live("RSB")).toBe(1);

    // A move in RES: a probe on RES's stream proves the event was
    // broadcast; by then any still-open RES stream in the page had it too.
    const probe = await sseProbe(p.base, "RES");
    try {
      await settle(page);
      apiCalls.length = 0;
      cli(["task", "RES-0001", "move", "doing"]);
      await probe.next("task");
      await settle(page);
      expect(apiCalls, "an RES event refetched something in the RSB view").toEqual([]);
    } finally {
      probe.close();
    }
    expect(streams.filter((s) => s.project === "RES").every((s) => s.ended)).toBe(true);
    await expect(card(page, r("RSB-0001"))).toBeVisible();
  });
});
