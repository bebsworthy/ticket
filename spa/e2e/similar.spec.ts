// SimilarPanel (TCK-0060) e2e against the REAL `ticket serve` + built
// dist, over the shared server's hermetic dev world (playwright.config.ts,
// TCK-mrnc) read-only: the default build IS the absent-embeddings
// case, so the live panel exercises the FTS fallback route end to end
// (200 `engine:"fts"` — rows or the invitation, never an error). The
// row-click navigation is proven against a ROUTE-MOCKED payload carrying
// the Rust-pinned FTS shape with a REAL sibling id (the same
// mock-don't-mutate pattern as the smoke spec's 409), so the click lands
// on a genuinely rendered detail page.

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type APIResponse } from "@playwright/test";
import { Ids, isTaskNew } from "./ids.ts";

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);

interface TaskRow {
  id: string;
  title: string;
  status: string;
}

async function taskRows(request: unknown): Promise<TaskRow[]> {
  const get = (url: string) =>
    (request as { get: (url: string) => Promise<APIResponse> }).get(url) as Promise<APIResponse>;
  for (const url of ["/api/projects/KITE/tasks", "/api/projects/KITE/tasks?status=done"]) {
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
    const code = row.id.split("-")[0] ?? "KITE";
    await page.goto(`/${code}/t/${encodeURIComponent(row.id)}`);
    // The panel renders whatever the real route answers — rows or the
    // invitation — but NEVER hides: a 501/422 here would fail the test.
    // NOTE the engine depends on the binary under test: a default build
    // answers fts, an embeddings build with a populated index answers
    // embeddings (the dev target/debug binary carries whatever feature
    // set last built it) — both are valid panel payloads.
    await expect(page.getByTestId("similar-panel")).toBeVisible();
    // TCK-0082: the heading counts the rows — "Similar N" (or bare
    // "Similar" when the invitation renders; sentence case, TCK-0101).
    await expect(page.getByTestId("similar-panel").locator("h2")).toHaveText(/^Similar( \d+)?$/);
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
    const code = host.id.split("-")[0] ?? "KITE";
    await page.route(`**/api/projects/*/tasks/${host.id}/similar`, (route) =>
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
    // TCK-0095: the snippet's hit renders as <mark>, never raw «» markers.
    await expect(panelRow.locator("mark")).toHaveText("match");
    await expect(panelRow).not.toContainText("«");
    await panelRow.click();
    // The navigation landed on the sibling's REAL detail page.
    await expect(page.getByTestId("detail-title")).toHaveText(sibling.title);
    expect(page.url()).toContain(`/t/${encodeURIComponent(sibling.id)}`);
  });
});

// The `+ related` affordance (TCK-0084) MUTATES — so it can never run
// against the read-only dogfood server the rest of this file reads (the
// first draft did exactly that and linked two real dogfood tickets; the
// fixture below is the same spawned-server shape as mobile.spec). Port
// 7894: unique among the fixture ports (7886-7893, 7895).
const linkPort = Number(process.env.TICKET_E2E_SIMILAR_LINK_PORT ?? 7894);
const linkBase = `http://127.0.0.1:${linkPort}`;
const here = dirname(fileURLToPath(import.meta.url)); // spa/e2e
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");

test.describe("the + related affordance (spawned server, hermetic temp project)", () => {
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

  test.beforeAll(async () => {
    if (!existsSync(bin)) throw new Error("the + related e2e needs `cargo build` first");
    home = mkdtempSync(join(tmpdir(), "ticket-similar-link-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "REL", "--path", project]);
    // Identical titles: the FTS fallback's similar is an ALL-title-words
    // conjunction, so the second ticket is the first's one true sibling.
    cli(["task", "new", "Sibling title words shared for the FTS match"]); // REL-0001
    cli(["task", "new", "Sibling title words shared for the FTS match"]); // REL-0002

    server = spawn(bin, ["serve", "--port", String(linkPort), "--no-open"], {
      cwd: project,
      env: { ...process.env, HOME: home, TICKET_SPA_DIR: dist },
      stdio: ["ignore", "pipe", "pipe"],
    });
    server.stdout?.on("data", () => undefined);
    server.stderr?.on("data", () => undefined);
    const deadline = Date.now() + 30_000;
    for (;;) {
      try {
        const response = await fetch(`${linkBase}/api/health`);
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

  test("one click links the suggestion and flips the row to its marked state", async ({ page }) => {
    await page.goto(r(`${linkBase}/REL/t/REL-0001`));
    const row = page.getByTestId("similar-row");
    await expect(row).toHaveCount(1);
    await expect(row).toHaveAttribute("data-id", r("REL-0002"));
    // One click links the sibling as related through the REAL server…
    await page.getByTestId("similar-link").click();
    // …the chip lands in the relations panel…
    await expect(
      page
        .getByTestId("relations-related")
        .locator(r('[data-testid="relations-chip"][data-id="REL-0002"]')),
    ).toHaveCount(1);
    // …and the refetch flips the row into its marked state (offer gone).
    await expect(row).toHaveAttribute("data-linked", "related");
    await expect(page.getByTestId("similar-link")).toHaveCount(0);
  });
});
