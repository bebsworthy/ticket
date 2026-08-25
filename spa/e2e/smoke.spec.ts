// SPA smoke over the real `ticket serve` + built dist (spec "Playwright
// smoke"): switcher loads the registry, board renders the project, detail
// deep-links work, and the seeded 409 renders the resolve commands
// VERBATIM. The live server runs against the repo's dogfood project
// READ-ONLY; the 409 is route-mocked with the exact shape the Rust suite
// pins (crates/ticket/tests/api.rs — including the byte-pinned two-space
// `--keep-db  SPEC`), so the browser test covers the RENDERING without
// mutating the project.

import { expect, test, type APIResponse } from "@playwright/test";

interface TaskRow {
  id: string;
  title: string;
  status: string;
}

async function firstTask(request: unknown): Promise<TaskRow> {
  const response = (await (request as { get: (url: string) => Promise<APIResponse> }).get(
    "/api/tasks",
  )) as APIResponse;
  expect(response.ok()).toBeTruthy();
  const body = (await response.json()) as { data: { rows: TaskRow[] } };
  const row = body.data.rows[0];
  if (!row) throw new Error("no tasks in /api/tasks — cannot smoke the board");
  return row;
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

  test("board renders the project's tickets in status columns", async ({ page }) => {
    await page.goto("/TCK");
    await expect(page.getByTestId("board")).toBeVisible();
    const cards = page.getByTestId("ticket-card");
    expect(await cards.count()).toBeGreaterThanOrEqual(1);
    const columns = page.getByTestId("board-column");
    expect(await columns.count()).toBeGreaterThanOrEqual(1);
    // A card deep-links into the detail route.
    await cards.first().click();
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
    await page.getByRole("button", { name: "check sync" }).click();
    const commands = page.getByTestId("conflict-command");
    await expect(commands).toHaveCount(2);
    await expect(commands.nth(0)).toHaveText(keepFile);
    await expect(commands.nth(1)).toHaveText(keepDb);
  });
});
