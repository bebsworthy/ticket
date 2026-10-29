// SPA smoke over the real `ticket serve` + built dist (spec "Playwright
// smoke"): switcher loads the registry, board renders the project, detail
// deep-links work, and the seeded 409 renders the resolve commands
// VERBATIM. The live server runs against the repo's dogfood project
// READ-ONLY; the 409 is route-mocked with the exact shape the Rust suite
// pins (crates/ticket/tests/api.rs — including the byte-pinned two-space
// `--keep-db  SPEC`), so the browser test covers the RENDERING without
// mutating the project.
//
// STATE-AGNOSTIC (GATE-4 F1): the dogfood's in-flight state is not a
// fixture — since v1 ALL 31 tickets are done (permanently), so bare
// `/api/tasks` (open-default) returns 0 rows and the board keeps every
// card inside the collapsed Closed group. The specs below therefore work
// for ANY project state with at least one ticket: `firstTask` falls back
// open → done, and the board spec expands the Closed group when the open
// columns are empty.

import { expect, test, type APIResponse } from "@playwright/test";

interface TaskRow {
  id: string;
  title: string;
  status: string;
}

// Any ticket works for these specs — prefer the open list (the API
// default), fall back to done (the all-closed dogfood state: bare
// /api/tasks returns 0 rows because the default scope is open-only).
async function firstTask(request: unknown): Promise<TaskRow> {
  const get = (url: string) =>
    (request as { get: (url: string) => Promise<APIResponse> }).get(url) as Promise<APIResponse>;
  for (const url of ["/api/tasks", "/api/tasks?status=done"]) {
    const response = await get(url);
    expect(response.ok()).toBeTruthy();
    const body = (await response.json()) as { data: { rows: TaskRow[] } };
    const row = body.data.rows[0];
    if (row) return row;
  }
  throw new Error("no tasks in /api/tasks (open) or /api/tasks?status=done — cannot smoke");
}

test.describe("SPA smoke (ticket serve + built dist)", () => {
  test("root redirects to the primary and the switcher lists the registry", async ({ page }) => {
    await page.goto("/");
    const select = page.getByTestId("project-switcher");
    await expect(select).toBeVisible();
    const options = select.locator("option");
    expect(await options.count()).toBeGreaterThanOrEqual(1);
    // The root route redirected into the primary's board.
    await expect(page.getByTestId("board")).toBeVisible();
  });

  test("board renders the project's tickets in status columns", async ({ page, request }) => {
    await page.goto("/TCK");
    await expect(page.getByTestId("board")).toBeVisible();
    // State-agnostic: when every ticket is closed (the permanent v1
    // dogfood state), the open columns render empty and all cards live in
    // the collapsed-by-default Closed group — expand it (probe: 31 cards
    // render; expansion is per-browser-context localStorage, so this
    // leaks nothing into the other specs).
    const openResponse = await request.get("/api/tasks");
    expect(openResponse.ok()).toBeTruthy();
    const openBody = (await openResponse.json()) as { data: { rows: TaskRow[] } };
    if (openBody.data.rows.length === 0) {
      const toggle = page.getByTestId("closed-toggle");
      await expect(toggle).toBeVisible();
      await toggle.click();
    }
    const cards = page.getByTestId("ticket-card");
    expect(await cards.count()).toBeGreaterThanOrEqual(1);
    const columns = page.getByTestId("board-column");
    expect(await columns.count()).toBeGreaterThanOrEqual(1);
    // A card opens the peek drawer (TCK-0111); its "Open full page"
    // deep-links into the detail route.
    await cards.first().click();
    await expect(page.getByTestId("peek").getByTestId("detail")).toBeVisible();
    expect(page.url()).toContain("?peek=");
    await page.getByTestId("peek-full").click();
    await expect(page.getByTestId("detail")).toBeVisible();
    expect(page.url()).toContain("/t/");
  });

  test("detail deep-link renders meta and sanitized markdown", async ({ page, request }) => {
    const row = await firstTask(request);
    const code = row.id.split("-")[0] ?? "TCK";
    await page.goto(`/${code}/t/${encodeURIComponent(row.id)}`);
    await expect(page.getByTestId("detail-title")).toHaveText(row.title);
    // The desc/spec went through the no-innerHTML renderer.
    await expect(page.locator(".md-render").first()).toBeVisible();
    await expect(page.locator(".md-render script")).toHaveCount(0);
  });

  test("a seeded sync 409 renders the byte-pinned commands verbatim", async ({ page, request }) => {
    const row = await firstTask(request);
    const code = row.id.split("-")[0] ?? "TCK";
    const keepFile = `ticket sync --keep-file /tmp/e2e/docs/tasks/${row.id}-Stub/spec.md`;
    const keepDb = `ticket sync --keep-db  ${row.id}:spec.md`; // two spaces — byte-pinned
    await page.route("**/api/sync", (route) =>
      route.fulfill({
        status: 409,
        contentType: "application/json",
        body: JSON.stringify({
          ok: true,
          data: {
            tickets: [],
            imports: [],
            adoptions: [],
            conflicts: [
              {
                path: `/tmp/e2e/docs/tasks/${row.id}-Stub/spec.md`,
                file_hash: "9b2f",
                db_rev: "5a1c",
                reason: "both sides changed since the last sync point",
                commands: { keep_file: keepFile, keep_db: keepDb },
              },
            ],
            extra: [],
            counts: { conflicts: 1, missing: 0, extra: 0, clean: 0 },
            stray_temp_files: [],
          },
        }),
      }),
    );

    await page.goto(`/${code}/t/${encodeURIComponent(row.id)}`);
    // D2 (TCK-0035): the sync probe lives inside the quiet disclosure.
    await page.getByTestId("sync-summary").click();
    await page.getByRole("button", { name: "check sync" }).click();
    const commands = page.getByTestId("conflict-command");
    await expect(commands).toHaveCount(2);
    await expect(commands.nth(0)).toHaveText(keepFile);
    await expect(commands.nth(1)).toHaveText(keepDb);
  });
});
