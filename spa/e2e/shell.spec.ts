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
// the switcher showing the served-but-unregistered project. A second server,
// started outside any project, covers the root picker (TCK-ej25).

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("app shell (spawned server, hermetic temp project, empty registry)", () => {
  /** The fixed hash id of the migrated ticket whose legacy id is SHL-0042. */
  const migrated = "SHL-k3v9";

  const p = useProject("SHL", () => {
    // TCK-0128: one MIGRATED ticket — a hash-id directory carrying
    // `was: SHL-0042`, adopted by `ticket sync` (adoption records the alias;
    // TCK-47ms: no `ticket migrate ids` any more) — so the legacy alias URL
    // has something to hit.
    const migratedDir = join(p.dir, "docs", "tasks", `${migrated}-Legacy_ticket`);
    mkdirSync(migratedDir, { recursive: true });
    writeFileSync(
      join(migratedDir, "ticket.md"),
      `---\nid: ${migrated}\nwas: SHL-0042\ntitle: Legacy ticket\nstatus: todo\ntheme:\nrelease:\n` +
        "created: 2026-01-01T00:00:00Z\nmodified: 2026-01-01T00:00:00Z\nclosed:\nrevision: x\n" +
        "blocks: []\nrelated: []\n---\n\n# Description\n\nMigrated from SHL-0042.\n",
    );
    cli(["sync"]);
    cli(["task", "new", "Shell fixture one", "--status", "todo"]); // SHL-0001
    cli(["task", "new", "Shell fixture two", "--status", "doing"]); // SHL-0002
  }, {
    // The served project is NOT in this (empty) registry.
    env: (p) => ({ TICKET_REGISTRY: join(p.world, "empty-registry.toml") }),
  });
  const { cli, ids, r } = p;

  test("the switcher shows the served project even when the registry doesn't list it", async ({ page }) => {
    const projects = await (await fetch(`${p.base}/api/projects`)).json();
    expect(projects.data).toEqual([]); // the precondition: unregistered
    await page.goto(`${p.base}/`);
    await expect(page.getByTestId("board")).toBeVisible();
    const select = page.getByTestId("project-switcher");
    await expect(select).toHaveValue("SHL");
    await expect(select.locator("option")).toHaveText(["SHL", "All questions"]);
    // No visible "Project" label; the select keeps its accessible name.
    // The "Project" label is screen-reader-only now (a 1px clipped box).
    const label = await page.getByTestId("project-switcher-label").boundingBox();
    expect(label === null || label.width <= 1).toBe(true);
    await expect(page.getByRole("combobox", { name: "Project" })).toBeVisible();
  });

  test("one tab style, ONE active tab; a ticket opened directly sits under the last view", async ({ page }) => {
    await page.goto(`${p.base}/SHL`);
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
    await expect(page.getByTestId("nav-board")).toHaveAttribute("href", "/SHL/board");
    await page.goto(r(`${p.base}/SHL/t/SHL-0001`));
    await expect(page.getByTestId("detail")).toBeVisible();
    await expect(current).toHaveAttribute("data-testid", "nav-board");
    // + New stays the single primary button in the header.
    await expect(page.locator("header.top .tk-btn-primary")).toHaveCount(1);
  });

  test("a visible Search ⌘K control opens the palette on desktop", async ({ page }) => {
    await page.goto(`${p.base}/SHL`);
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
    await page.goto(`${p.base}/SHL`);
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
    await page.goto(`${p.base}/SHL/nowhere/at/all`);
    await expect(page.getByTestId("notfound")).toBeVisible();
    await expect(page.getByTestId("notfound")).toContainText("/SHL/nowhere/at/all");
    await expect(page.getByTestId("nav-board")).toBeVisible();
    await expect(page.getByTestId("project-switcher")).toHaveValue("SHL");
    await page.getByTestId("notfound-back").click();
    await expect(page.getByTestId("board")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe("/SHL/board");
  });

  test("/:code/:id is an alias: the URL becomes /:code/t/:id; themes and q still win", async ({ page }) => {
    await page.goto(r(`${p.base}/SHL/SHL-0002`));
    await expect(page.getByTestId("detail")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(r("/SHL/t/SHL-0002"));
    // A hash id in any case canonicalizes (code upper, suffix lower).
    await page.goto(`${p.base}/SHL/${ids.id("SHL-0001").toLowerCase()}`);
    await expect(page.getByTestId("detail")).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(r("/SHL/t/SHL-0001"));
    // TCK-0128: a legacy number (`shl-42` → SHL-0042, an alias) lands on the
    // migrated ticket and the URL becomes its canonical hash id.
    expect(migrated).toMatch(/^SHL-[0-9a-z]{4,}$/);
    await page.goto(`${p.base}/SHL/shl-42`);
    await expect(page.getByTestId("detail-title")).toHaveText("Legacy ticket");
    await expect.poll(() => new URL(page.url()).pathname).toBe(`/SHL/t/${migrated}`);
    await page.goto(`${p.base}/SHL/t/SHL-0042`);
    await expect.poll(() => new URL(page.url()).pathname).toBe(`/SHL/t/${migrated}`);
    await page.goto(`${p.base}/SHL/themes`);
    await expect(page.getByTestId("themes")).toBeVisible();
    await page.goto(`${p.base}/SHL/q`);
    await expect(page.getByTestId("questions-inbox")).toBeVisible();
  });
});

// TCK-ej25: `ticket serve` started outside any project — `/` is the picker.
test.describe("root picker (server with no boot project)", () => {
  const p = useProject("PKR", (p) => {
    p.cli(["task", "new", "Picker fixture", "--status", "todo"]);
    const other = join(p.world, "other");
    mkdirSync(other, { recursive: true });
    p.cli(["init", "OTH", "--path", other]);
  }, { serveFrom: (p) => p.world });

  test("/ lists the registered projects and a card opens its board", async ({ page }) => {
    const health = await (await fetch(`${p.base}/api/health`)).json();
    expect(health.data.served).toBeNull(); // the precondition
    await page.goto(`${p.base}/`);
    await expect(page.getByTestId("project-card")).toHaveText([/PKR/, /OTH/]);
    await expect(page.getByTestId("root-primary")).toHaveCount(0);
    await expect(page.getByText("None yet")).toHaveCount(0);
    expect(new URL(page.url()).pathname).toBe("/");

    await page.getByTestId("project-card").filter({ hasText: "PKR" }).click();
    await expect(page.getByTestId("board")).toBeVisible();
    await expect(page.getByTestId("ticket-card")).toHaveText(/Picker fixture/);
    await expect(page.getByTestId("project-switcher")).toHaveValue("PKR");
    expect(new URL(page.url()).pathname).toBe("/PKR/board");
    // "/" is a real page here, so Back returns to it.
    await page.goBack();
    await expect(page.getByTestId("project-card")).toHaveCount(2);
  });

  test("an unreadable registry is an error, not an empty list", async ({ page }) => {
    const registry = join(p.world, "registry");
    const intact = readFileSync(registry);
    try {
      writeFileSync(registry, "not = [toml");
      await page.goto(`${p.base}/`);
      await expect(page.getByTestId("projects-error")).toContainText("registry");
      await expect(page.getByText("None yet")).toHaveCount(0);
    } finally {
      writeFileSync(registry, intact);
    }
  });

  test("an empty registry shows the init hint", async ({ page }) => {
    const registry = join(p.world, "registry");
    const intact = readFileSync(registry);
    try {
      writeFileSync(registry, "");
      await page.goto(`${p.base}/`);
      await expect(page.getByText("None yet")).toBeVisible();
      await expect(page.getByTestId("projects-error")).toHaveCount(0);
    } finally {
      writeFileSync(registry, intact);
    }
  });
});
