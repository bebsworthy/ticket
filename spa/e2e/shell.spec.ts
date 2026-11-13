// The app shell e2e (TCK-0100) — on a SPAWNED `ticket serve` over a
// HERMETIC temp project (the board.spec shape; never the dogfood repo).
// The server runs with an EMPTY registry (TICKET_REGISTRY → a fresh
// path), so the served project is deliberately unregistered — the case
// where the project switcher used to render blank.
//
// Covers: one tab style with a single active state (Board stays active on
// a ticket detail), the visible Search ⌘K entry opening the palette, the
// system / light / dark theme choice (persisted; "system" follows
// prefers-color-scheme LIVE), the 404 rendered inside the shell with a way
// back, the `/:code/:id` alias replacing the URL with `/:code/t/:id`, and
// the switcher showing the served-but-unregistered project.

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import { Ids, isTaskNew } from "./ids.ts";

const here = dirname(fileURLToPath(import.meta.url)); // spa/e2e
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");
// 7896: unique among the fixture ports (7887-7895 are the other specs').
const port = Number(process.env.TICKET_E2E_SHELL_PORT ?? 7896);
const base = `http://127.0.0.1:${port}`;

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);

if (!existsSync(bin)) throw new Error("shell e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("shell e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

test.describe("app shell (spawned server, hermetic temp project, empty registry)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;
  /** The hash id `ticket migrate ids` gave the legacy SHL-0042. */
  let migrated = "";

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
    home = mkdtempSync(join(tmpdir(), "ticket-shell-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "SHL", "--path", project]);
    // TCK-0128: one MIGRATED ticket — a legacy `SHL-0042` directory, adopted
    // by `ticket sync`, then `ticket migrate ids` (git-backed, this spec's
    // own HOME registry) — so the legacy alias URL has something to hit.
    const git = (args: string[]): void => {
      execFileSync("git", args, { cwd: project, env: { ...process.env, HOME: home }, stdio: "ignore" });
    };
    git(["init", "-q"]);
    git(["config", "user.email", "e2e@example.invalid"]);
    git(["config", "user.name", "e2e"]);
    writeFileSync(join(project, ".gitignore"), "/.ticket/*.db*\n");
    const legacyDir = join(project, "docs", "tasks", "SHL-0042-Legacy_ticket");
    mkdirSync(legacyDir, { recursive: true });
    writeFileSync(
      join(legacyDir, "ticket.md"),
      "---\nid: SHL-0042\ntitle: Legacy ticket\nstatus: todo\ntheme:\nrelease:\n" +
        "created: 2026-01-01T00:00:00Z\nmodified: 2026-01-01T00:00:00Z\nclosed:\nrevision: x\n" +
        "blocks: []\nrelated: []\n---\n\n# Description\n\nMigrated from SHL-0042.\n",
    );
    cli(["sync"]);
    git(["add", "-A"]);
    git(["commit", "-qm", "legacy"]);
    cli(["migrate", "ids"]);
    migrated = (JSON.parse(cli(["--json", "task", "SHL-0042"])) as { data: { ticket: { id: string } } }).data
      .ticket.id;
    cli(["task", "new", "Shell fixture one", "--status", "todo"]); // SHL-0001
    cli(["task", "new", "Shell fixture two", "--status", "doing"]); // SHL-0002

    server = spawn(bin, ["serve", "--port", String(port), "--no-open"], {
      cwd: project,
      env: {
        ...process.env,
        HOME: home,
        TICKET_SPA_DIR: dist,
        // The served project is NOT in this (empty) registry.
        TICKET_REGISTRY: join(home, "empty-registry.toml"),
      },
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

  test("the switcher shows the served project even when the registry doesn't list it", async ({ page }) => {
    const projects = await (await fetch(`${base}/api/projects`)).json();
    expect(projects.data).toEqual([]); // the precondition: unregistered
    await page.goto(`${base}/`);
    await expect(page.getByTestId("board")).toBeVisible();
    const select = page.getByTestId("project-switcher");
    await expect(select).toHaveValue("SHL");
    await expect(select.locator("option")).toHaveText(["SHL"]);
    // No visible "Project" label; the select keeps its accessible name.
    // The "Project" label is screen-reader-only now (a 1px clipped box).
    const label = await page.locator(".switcher .sr").boundingBox();
    expect(label === null || label.width <= 1).toBe(true);
    await expect(page.getByRole("combobox", { name: "Project" })).toBeVisible();
  });

  test("one tab style, ONE active tab; Board stays active on a ticket detail", async ({ page }) => {
    await page.goto(`${base}/SHL`);
    const current = page.locator('nav[aria-label="Views"] [aria-current="page"]');
    await expect(current).toHaveCount(1);
    await expect(current).toHaveAttribute("data-testid", "nav-board");
    await page.getByTestId("nav-themes").click();
    await expect(page.getByTestId("themes")).toBeVisible();
    await expect(current).toHaveAttribute("data-testid", "nav-themes");
    await page.getByTestId("nav-questions").click();
    await expect(page.getByTestId("questions-inbox")).toBeVisible();
    await expect(current).toHaveAttribute("data-testid", "nav-questions");
    // Tabs are links: the URL is on the element (⌘-click = new tab).
    await expect(page.getByTestId("nav-board")).toHaveAttribute("href", "/SHL");
    await page.goto(r(`${base}/SHL/t/SHL-0001`));
    await expect(page.getByTestId("detail")).toBeVisible();
    await expect(current).toHaveAttribute("data-testid", "nav-board");
    // + New stays the single primary button in the header.
    await expect(page.locator("header.top .tk-btn-primary")).toHaveCount(1);
  });

  test("a visible Search ⌘K control opens the palette on desktop", async ({ page }) => {
    await page.goto(`${base}/SHL`);
    const search = page.getByTestId("nav-palette");
    await expect(search).toBeVisible();
    await expect(search).toContainText("Search");
    await expect(search.locator("kbd")).toHaveText(/⌘K|Ctrl K/);
    await expect(page.getByTestId("nav-help")).toBeVisible();
    await expect(page.getByTestId("nav-menu")).toBeHidden(); // phone-only
    await search.click();
    await expect(page.getByTestId("command-palette")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("command-palette")).toHaveCount(0);
  });

  test("theme: system / light / dark — persisted, and system follows the OS live", async ({ page }) => {
    await page.emulateMedia({ colorScheme: "dark" });
    await page.goto(`${base}/SHL`);
    const html = page.locator("html");
    // First visit = system, which follows the (dark) OS.
    await expect(page.getByTestId("theme-mode-system")).toHaveAttribute("aria-checked", "true");
    await expect(html).toHaveAttribute("data-theme", "dark");
    await page.emulateMedia({ colorScheme: "light" });
    await expect(html).toHaveAttribute("data-theme", "light"); // live, no reload

    await page.getByTestId("theme-mode-dark").click();
    await expect(html).toHaveAttribute("data-theme", "dark");
    await expect(page.getByTestId("theme-mode-dark")).toHaveAttribute("aria-checked", "true");
    await page.reload();
    await expect(html).toHaveAttribute("data-theme", "dark"); // persisted
    await page.emulateMedia({ colorScheme: "dark" });
    await page.getByTestId("theme-mode-light").click();
    await expect(html).toHaveAttribute("data-theme", "light"); // explicit beats the OS
    await page.getByTestId("theme-mode-system").click();
    await expect(html).toHaveAttribute("data-theme", "dark");

    // The palette's "Toggle dark mode" still drives the same switch.
    await page.keyboard.press("Meta+k");
    await page.getByTestId("palette-input").fill("toggle dark");
    await page.keyboard.press("Enter");
    await expect(html).toHaveAttribute("data-theme", "light");
    await expect(page.getByTestId("theme-mode-light")).toHaveAttribute("aria-checked", "true");
  });

  test("the 404 renders inside the shell with nav and a link back to the board", async ({ page }) => {
    await page.goto(`${base}/SHL/nowhere/at/all`);
    await expect(page.getByTestId("notfound")).toBeVisible();
    await expect(page.getByTestId("notfound")).toContainText("/SHL/nowhere/at/all");
    await expect(page.getByTestId("nav-board")).toBeVisible();
    await expect(page.getByTestId("project-switcher")).toHaveValue("SHL");
    await page.getByTestId("notfound-back").click();
    await expect(page.getByTestId("board")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe("/SHL");
  });

  test("/:code/:id is an alias: the URL becomes /:code/t/:id; themes and q still win", async ({ page }) => {
    await page.goto(r(`${base}/SHL/SHL-0002`));
    await expect(page.getByTestId("detail")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(r("/SHL/t/SHL-0002"));
    // A hash id in any case canonicalizes (code upper, suffix lower).
    await page.goto(`${base}/SHL/${ids.id("SHL-0001").toLowerCase()}`);
    await expect(page.getByTestId("detail")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(r("/SHL/t/SHL-0001"));
    // TCK-0128: a legacy number (`shl-42` → SHL-0042, an alias) lands on the
    // migrated ticket and the URL becomes its canonical hash id.
    expect(migrated).toMatch(/^SHL-[0-9a-z]{4,}$/);
    await page.goto(`${base}/SHL/shl-42`);
    await expect(page.getByTestId("detail-title")).toHaveText("Legacy ticket");
    await expect.poll(() => new URL(page.url()).pathname).toBe(`/SHL/t/${migrated}`);
    await page.goto(`${base}/SHL/t/SHL-0042`);
    await expect.poll(() => new URL(page.url()).pathname).toBe(`/SHL/t/${migrated}`);
    await page.goto(`${base}/SHL/themes`);
    await expect(page.getByTestId("themes")).toBeVisible();
    await page.goto(`${base}/SHL/q`);
    await expect(page.getByTestId("questions-inbox")).toBeVisible();
  });
});
