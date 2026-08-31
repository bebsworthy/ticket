// SimilarPanel (TCK-0060) e2e against the REAL `ticket serve` + built
// dist, dogfood READ-ONLY: the default build IS the absent-embeddings
// case, so the live panel exercises the FTS fallback route end to end
// (200 `engine:"fts"` — rows or the invitation, never an error). The
// row-click navigation is proven against a ROUTE-MOCKED payload carrying
// the Rust-pinned FTS shape with a REAL sibling id (the same
// mock-don't-mutate pattern as the smoke spec's 409), so the click lands
// on a genuinely rendered detail page.

import { expect, test, type APIResponse } from "@playwright/test";

interface TaskRow {
  id: string;
  title: string;
  status: string;
}

async function taskRows(request: unknown): Promise<TaskRow[]> {
  const get = (url: string) =>
    (request as { get: (url: string) => Promise<APIResponse> }).get(url) as Promise<APIResponse>;
  for (const url of ["/api/tasks", "/api/tasks?status=done"]) {
    const response = await get(url);
    expect(response.ok()).toBeTruthy();
    const body = (await response.json()) as { data: { rows: TaskRow[] } };
    if (body.data.rows.length >= 1) return body.data.rows;
  }
  throw new Error("no tasks in /api/tasks (open) or /api/tasks?status=done — cannot run");
}

test.describe("the similar panel on the detail page (TCK-0060)", () => {
  test("the real server feeds the panel (live leg — either engine)", async ({
    page,
    request,
  }) => {
    const rows = await taskRows(request);
    const row = rows[0]!;
    const code = row.id.split("-")[0] ?? "TCK";
    await page.goto(`/${code}/t/${encodeURIComponent(row.id)}`);
    // The panel renders whatever the real route answers — rows or the
    // invitation — but NEVER hides: a 501/422 here would fail the test.
    // NOTE the engine depends on the binary under test: a default build
    // answers fts, an embeddings build with a populated index answers
    // embeddings (the dev target/debug binary carries whatever feature
    // set last built it) — both are valid panel payloads.
    await expect(page.getByTestId("similar-panel")).toBeVisible();
    // TCK-0082: the heading counts the rows — "similar N" (or bare
    // "similar" when the invitation renders).
    await expect(page.getByTestId("similar-panel").locator("h2")).toHaveText(/^similar( \d+)?$/);
    // Either outcome is a healthy payload: matching rows (engine-tagged)
    // or the empty invitation (the dogfood's first title may match
    // nothing — that is data, not a failure).
    await expect(
      page.getByTestId("similar-row").first().or(page.getByTestId("similar-empty")),
    ).toBeVisible();
    for (const row of await page.getByTestId("similar-row").all()) {
      expect(await row.getAttribute("data-engine")).toMatch(/^(fts|embeddings)$/);
    }
  });

  test("an FTS row navigates palette-style to the sibling's detail", async ({ page, request }) => {
    const rows = await taskRows(request);
    expect(rows.length).toBeGreaterThanOrEqual(2);
    const [host, sibling] = [rows[0]!, rows[1]!];
    const code = host.id.split("-")[0] ?? "TCK";
    await page.route(`**/api/tasks/${host.id}/similar`, (route) =>
      route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          ok: true,
          data: {
            engine: "fts",
            rows: [{ id: sibling.id, title: sibling.title, snippet: "title: «match»" }],
            shown: 1,
            total: 1,
          },
        }),
      }),
    );

    await page.goto(`/${code}/t/${encodeURIComponent(host.id)}`);
    const panelRow = page.getByTestId("similar-row");
    await expect(panelRow).toHaveCount(1);
    await expect(panelRow).toHaveAttribute("data-engine", "fts");
    await expect(panelRow).toHaveAttribute("data-id", sibling.id);
    await panelRow.click();
    // The navigation landed on the sibling's REAL detail page.
    await expect(page.getByTestId("detail-title")).toHaveText(sibling.title);
    expect(page.url()).toContain(`/t/${encodeURIComponent(sibling.id)}`);
  });

  test("`+ related` on an unlinked row closes the loop (TCK-0084)", async ({ page, request }) => {
    const rows = await taskRows(request);
    expect(rows.length).toBeGreaterThanOrEqual(2);
    const [host, stranger] = [rows[0]!, rows[1]!];
    const code = host.id.split("-")[0] ?? "TCK";
    await page.route(`**/api/tasks/${host.id}/similar`, (route) =>
      route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          ok: true,
          data: {
            engine: "fts",
            rows: [{ id: stranger.id, title: stranger.title, snippet: "title: «match»" }],
            shown: 1,
            total: 1,
          },
        }),
      }),
    );

    await page.goto(`/${code}/t/${encodeURIComponent(host.id)}`);
    const panelRow = page.getByTestId("similar-row");
    await expect(panelRow).toHaveCount(1);
    // One click links the stranger as related through the REAL server…
    await page.getByTestId("similar-link").click();
    // …the chip lands in the relations panel…
    await expect(
      page
        .getByTestId("relations-related")
        .locator(`[data-testid="relations-chip"][data-id="${stranger.id}"]`),
    ).toHaveCount(1);
    // …and the refetch flips the row into its marked state (offer gone).
    await expect(panelRow).toHaveAttribute("data-linked", "related");
    await expect(page.getByTestId("similar-link")).toHaveCount(0);
  });
});
