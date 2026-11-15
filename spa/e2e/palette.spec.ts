// Palette e2e (TCK-0055) — the ⌘K palette as an ACTOR, against a SPAWNED
// `ticket serve` on a HERMETIC temp project seeded via the CLI (the
// board.spec.ts pattern, own port + env override so both fixtures can
// coexist). READ-ONLY on the fixture: every command exercised here
// changes only view state (URL params, localStorage) or reads data —
// nothing mutates tickets.
//
// Covers: ⌘K and ctrl+k open, "clear filters" applied to a seeded
// ?theme= URL (param stripped, select reset), "Keyboard shortcuts" →
// the help sheet, and the full-text
// jump fallback: a word seeded ONLY in a ticket body (CLI `desc set`)
// jumps to the ticket, labelled "body match". TCK-0095: the server's
// real `«…»`-marked snippet renders its hit as <mark>, no raw markers.
// TCK-0094: id-shaped queries resolve the CLOSED PAL-0004 as the first
// row and Enter jumps; an unknown id shows no row; TCK-0128: the ids are
// hash ids, so the queries are the real id in either case (`PAL-K3V9`,
// `pal-k3v9` → canonical `PAL-k3v9`) — the legacy number forms (`pal-4`,
// a bare `4`) need a migrated (`was:`-aliased) ticket and are covered by the shell spec's
// alias test instead;
// and Enter pressed right after typing acts on the NEW query, never the
// previous query's still-listed rows.

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { Ids, isTaskNew } from "./ids.ts";

const here = dirname(fileURLToPath(import.meta.url)); // spa/e2e
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");
// unique; see TCK-thyp
const port = Number(process.env.TICKET_E2E_PALETTE_PORT ?? 7889);
const base = `http://127.0.0.1:${port}`;

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);
// Lives only in PAL-0003's DESCRIPTION — no title contains it, so the
// title-scope search misses and the body fallback must carry the jump.
const BODY_WORD = "xyloframe";

if (!existsSync(bin)) throw new Error("palette e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("palette e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

test.describe("palette (spawned server, hermetic temp project)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;

  function cliRaw(args: string[], options: { input?: string } = {}): string {
    return execFileSync(bin, args, {
      cwd: project,
      env: { ...process.env, HOME: home },
      encoding: "utf8",
      stdio: ["pipe", "pipe", "pipe"],
      ...(options.input !== undefined ? { input: options.input } : {}),
    });
  }

  function cli(args: string[], options: { input?: string } = {}): string {
    const input = options.input !== undefined ? { input: ids.real(options.input) } : {};
    const out = cliRaw(ids.args(args), { ...options, ...input });
    if (isTaskNew(args)) ids.learnOutput(out);
    return out;
  }

  test.beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), "ticket-palette-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "PAL", "--path", project]); // seeds the default themes, web-ui included

    cli(["task", "new", "Palette foundation", "--status", "todo", "--theme", "web-ui", "--release", "3"]); // PAL-0001
    cli(["task", "new", "Smurf herder", "--status", "idea"]); // PAL-0002
    cli(["task", "new", "Body word carrier", "--status", "todo"]); // PAL-0003
    cli(["task", "new", "Closed carrier", "--status", "done"]); // PAL-0004 (TCK-0094)
    cli(["task", r("PAL-0003"), "desc", "set"], {
      input: `A seeded description.\n\nThe word ${BODY_WORD} appears nowhere in any title.\n`,
    });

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

  async function openPalette(page: import("@playwright/test").Page, key = "Control+k"): Promise<void> {
    await page.keyboard.press(key);
    await expect(page.getByTestId("command-palette")).toBeVisible();
    await expect(page.getByTestId("palette-input")).toBeFocused();
  }

  test("⌘K opens the palette; ctrl+k does too", async ({ page }) => {
    await page.goto(`${base}/PAL`);
    await expect(page.locator(r('[data-id="PAL-0001"]'))).toBeVisible();
    await openPalette(page, "Meta+k");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("command-palette")).toHaveCount(0);
    await openPalette(page, "Control+k");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("command-palette")).toHaveCount(0);
  });

  test("clear filters: a seeded ?theme= URL loses the param and the select resets", async ({ page }) => {
    await page.goto(`${base}/PAL?theme=web-ui`);
    await expect(page.locator(r('[data-id="PAL-0001"]'))).toBeVisible(); // the themed card
    await expect(page.locator(r('[data-id="PAL-0002"]'))).toHaveCount(0); // filtered away
    await openPalette(page);
    await page.getByTestId("palette-input").fill("clear");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/\/PAL$/);
    await expect(page.getByTestId("filter-theme")).toHaveValue("");
    await expect(page.locator(r('[data-id="PAL-0002"]'))).toBeVisible();
  });

  test("Keyboard shortcuts: the palette opens the help sheet", async ({ page }) => {
    await page.goto(`${base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill("shortcuts");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("shortcut-help")).toBeVisible();
    await page.keyboard.press("Escape"); // close the sheet (state-neutral)
    await expect(page.getByTestId("shortcut-help")).toHaveCount(0);
  });

  test("snippet hits render as <mark>, never raw «» markers (TCK-0095)", async ({ page }) => {
    await page.goto(`${base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill("foundation");
    const row = page.locator(r('[data-testid="palette-result"][data-id="PAL-0001"]'));
    await expect(row).toBeVisible();
    await expect(row.locator("mark")).toHaveText("foundation");
    await expect(row).toContainText("Palette foundation");
    await expect(row).not.toContainText("«");
    await expect(row).not.toContainText("»");
  });

  for (const variant of ["upper-case", "lower-case"]) {
    test(`id jump: the ${variant} id resolves the closed PAL-0004 first; Enter jumps (TCK-0094)`, async ({ page }) => {
      const id = ids.id("PAL-0004");
      const query = variant === "upper-case" ? id.toUpperCase() : id.toLowerCase();
      await page.goto(`${base}/PAL`);
      await openPalette(page);
      await page.getByTestId("palette-input").fill(query);
      const row = page.locator('[data-testid="palette-result"][data-match="id"]');
      await expect(row).toHaveAttribute("data-id", r("PAL-0004"));
      await expect(row).toContainText("Closed carrier");
      await expect(row.getByTestId("status-badge")).toHaveText("done");
      await expect(page.locator('[data-testid="palette-list"] [role="option"]').first()).toHaveAttribute(
        "aria-selected",
        "true",
      );
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(new RegExp(`\\/PAL\\/t\\/${ids.id("PAL-0004")}$`));
      await expect(page.getByTestId("detail-title")).toHaveText("Closed carrier");
    });
  }

  test("Enter right after typing acts on the new query, not the stale rows (TCK-0094)", async ({ page }) => {
    await page.goto(`${base}/PAL`);
    await openPalette(page);
    const input = page.getByTestId("palette-input");
    await input.fill("foundation");
    await expect(page.locator(r('[data-testid="palette-result"][data-id="PAL-0001"]'))).toBeVisible();
    await input.fill(ids.id("PAL-0004").toLowerCase());
    await page.keyboard.press("Enter"); // inside the debounce — PAL-0001 is still listed
    await expect(page).toHaveURL(new RegExp(`\\/PAL\\/t\\/${ids.id("PAL-0004")}$`));
    await expect(page.getByTestId("detail-title")).toHaveText("Closed carrier");
  });

  test("id jump: an unknown id yields no row and no error (TCK-0094)", async ({ page }) => {
    await page.goto(`${base}/PAL`);
    await openPalette(page);
    const probe = page.waitForResponse((response) => response.url().endsWith(r("/api/projects/PAL/tasks/PAL-0099")));
    await page.getByTestId("palette-input").fill(r("PAL-0099"));
    expect((await probe).status()).toBe(404); // the exact-id probe ran and missed
    await expect(page.getByTestId("palette-empty")).toHaveText("No tickets match");
    await expect(page.locator('[data-match="id"]')).toHaveCount(0);
  });

  test("body fallback: a body-only word jumps to the ticket, labelled body match", async ({ page }) => {
    await page.goto(`${base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill(BODY_WORD);
    const row = page.locator(r('[data-testid="palette-result"][data-id="PAL-0003"]'));
    await expect(row).toBeVisible();
    await expect(row).toContainText("body match");
    await page.keyboard.press("Enter"); // the row holds the active cursor
    await expect(page).toHaveURL(new RegExp(`\\/PAL\\/t\\/${ids.id("PAL-0003")}$`));
    await expect(page.getByTestId("detail-title")).toHaveText("Body word carrier");
  });
});
