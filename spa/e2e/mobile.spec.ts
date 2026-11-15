// Mobile e2e (TCK-0078) — the acceptance surface for the touch/viewport
// pass, run ONLY under the mobile Playwright project (iPhone 13 emulation:
// touch, 390×844, DPR 3, coarse pointer — the emulation is what turns the
// coarse-pointer CSS gates on). Same spawned-server shape as board.spec:
// a hermetic temp project (HOME injected, real registry untouched), the
// built debug binary serving the BUILT dist on its own port. Mutations
// are legal here — nothing touches the dogfood project.
//
// Covers the ruled acceptance: cards no longer claim touch gestures
// (touch-action released; a touch press never arms the drag — while a
// mouse press still does), the shell fits 360px in ONE header row with nav,
// search, help, and the theme choice behind the menu button (TCK-0100) and
// no horizontal page scroll, the palette/help entries exist on touch (menu)
// and on desktop (header), a kebab Move-to…
// completes a status change by tap, and on the stacked detail the
// metadata leads while the edit-mode Save bar stays in the viewport.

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
// 7885: unique among the fixture ports (7887-7899 are the other specs';
// assets.spec.ts also defaulted to 7895, which raced this server's bind
// when the desktop and mobile legs ran in parallel) so a parallel
// desktop-suite run can never race this server's bind.
// unique; see TCK-thyp
const port = Number(process.env.TICKET_E2E_MOBILE_PORT ?? 7885);
const base = `http://127.0.0.1:${port}`;

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);

if (!existsSync(bin)) throw new Error("mobile e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("mobile e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

test.describe("mobile (spawned server, hermetic temp project)", () => {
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
    home = mkdtempSync(join(tmpdir(), "ticket-mobile-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "MOB", "--path", project]);

    cli(["task", "new", "Mobile fixture one", "--status", "todo"]); // MOB-0001
    cli(["task", "new", "Mobile fixture two", "--status", "idea"]); // MOB-0002
    cli(["task", "new", "Mobile fixture three", "--status", "doing"]); // MOB-0003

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

  test("cards release touch gestures; a touch press never arms the drag (a mouse press still does)", async ({
    page,
  }) => {
    await page.goto(`${base}/MOB`);
    const card = page.locator(r('[data-id="MOB-0002"]'));
    await expect(card).toBeVisible();

    // The gesture contract: the card no longer claims touch pan gestures
    // (F1's `touch-action: none` is gone — browser semantics make this
    // the property a real finger scroll follows).
    const touchAction = await card.evaluate((el) => getComputedStyle(el).touchAction);
    expect(touchAction).not.toBe("none");

    // The drag gate (q-000015): dispatch real pointer sequences. A touch
    // press crossing the threshold must produce NO ghost; the identical
    // mouse sequence must produce one.
    const box = await card.boundingBox();
    if (!box) throw new Error("missing card box");
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    const press = (type: string) => ({
      pointerId: 1,
      pointerType: type,
      button: 0,
      buttons: 1,
      isPrimary: true,
      clientX: x,
      clientY: y,
      bubbles: true,
    });
    await card.dispatchEvent("pointerdown", press("touch"));
    await page.locator("body").dispatchEvent("pointermove", {
      ...press("touch"),
      clientX: x + 40,
      clientY: y + 40,
    });
    await expect(page.locator(".drag-ghost")).toHaveCount(0);
    await page.locator("body").dispatchEvent("pointerup", {
      ...press("touch"),
      clientX: x + 40,
      clientY: y + 40,
    });

    await card.dispatchEvent("pointerdown", press("mouse"));
    await page.locator("body").dispatchEvent("pointermove", {
      ...press("mouse"),
      clientX: x + 40,
      clientY: y + 40,
    });
    await expect(page.locator(".drag-ghost")).toBeVisible(); // mouse DnD unchanged
    await page.keyboard.press("Escape"); // cancel — state-neutral cleanup
    await expect(page.locator(".drag-ghost")).toHaveCount(0);
    await expect(page.locator(r('[data-status="idea"] [data-id="MOB-0002"]'))).toBeVisible();
  });

  test("shell fits 360px: ONE header row; the menu reveals nav, search, help, theme; no horizontal scroll", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 360, height: 740 });
    await page.goto(`${base}/MOB`);
    await expect(page.getByTestId("board")).toBeVisible();

    // TCK-0100: the chrome is one compact row — switcher · + New · menu —
    // (TCK-0078's wrap took three rows, ~145px) and no visible "Project".
    const header = await page.locator("header.top").boundingBox();
    expect(header).not.toBeNull();
    expect(header!.height).toBeLessThan(64);
    for (const id of ["project-switcher", "nav-new-ticket", "nav-menu"]) {
      const box = await page.getByTestId(id).boundingBox();
      expect(box, id).not.toBeNull();
      expect(box!.x + box!.width, id).toBeLessThanOrEqual(360);
      expect(box!.y + box!.height, id).toBeLessThanOrEqual(header!.y + header!.height);
    }
    // The "Project" label is screen-reader-only now (a 1px clipped box).
    const label = await page.locator(".switcher .sr").boundingBox();
    expect(label === null || label.width <= 1).toBe(true);
    await expect(page.getByTestId("nav-board")).toBeHidden();

    // The menu button reveals everything else, all inside 360px.
    const menu = page.getByTestId("nav-menu");
    await menu.click();
    await expect(menu).toHaveAttribute("aria-expanded", "true");
    for (const id of ["nav-board", "nav-themes", "nav-questions", "nav-palette", "nav-help", "theme-toggle"]) {
      const box = await page.getByTestId(id).boundingBox();
      expect(box, id).not.toBeNull();
      expect(box!.x, id).toBeGreaterThanOrEqual(0);
      expect(box!.x + box!.width, id).toBeLessThanOrEqual(360);
    }
    // Navigating from the menu closes it.
    await page.getByTestId("nav-themes").click();
    await expect(page.getByTestId("themes")).toBeVisible();
    await expect(menu).toHaveAttribute("aria-expanded", "false");
    await expect(page.getByTestId("nav-themes")).toBeHidden();
    // An outside tap closes it too.
    await menu.click();
    await expect(page.getByTestId("nav-board")).toBeVisible();
    await page.locator("main").click({ position: { x: 10, y: 300 } });
    await expect(menu).toHaveAttribute("aria-expanded", "false");

    const overflow = await page.evaluate(
      () => document.scrollingElement?.scrollWidth ?? document.documentElement.scrollWidth,
    );
    expect(overflow).toBeLessThanOrEqual(361);
  });

  test("palette + help: menu entries on a phone; visible header buttons on desktop (TCK-0100)", async ({ page, browser }) => {
    await page.goto(`${base}/MOB`);
    // Touch context: both live in the phone menu and both open.
    await page.getByTestId("nav-menu").click();
    const jump = page.getByTestId("nav-palette");
    await expect(jump).toBeVisible();
    await jump.click();
    await expect(page.getByTestId("command-palette")).toBeVisible();
    await page.keyboard.press("Escape");
    await page.getByTestId("nav-menu").click();
    await page.getByTestId("nav-help").click();
    await expect(page.getByTestId("shortcut-help")).toBeVisible();
    await page.getByTestId("help-overlay").click({ position: { x: 8, y: 8 } });
    await expect(page.getByTestId("shortcut-help")).toHaveCount(0);

    // Desktop context (fine pointer, no touch): TCK-0100 shows the Search
    // field and ? in the header itself — no menu button. The parent
    // project emulates a phone, and contexts inherit its device options —
    // so the desktop regime is asserted EXPLICITLY here.
    const desktop = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      hasTouch: false,
      isMobile: false,
    });
    const page2 = await desktop.newPage();
    await page2.goto(`${base}/MOB`);
    await expect(page2.getByTestId("nav-palette")).toBeVisible();
    await expect(page2.getByTestId("nav-palette")).toContainText("Search");
    await expect(page2.getByTestId("nav-help")).toBeVisible();
    await expect(page2.getByTestId("nav-menu")).toBeHidden();
    await desktop.close();
  });

  test("kebab Move-to… completes a status change by tap (the touch move path)", async ({ page }) => {
    await page.goto(`${base}/MOB`);
    const kebab = page.locator(r('[data-id="MOB-0002"] [data-testid="card-menu-button"]'));
    // The kebab may sit in a horizontally-off-viewport lane: scroll it into
    // view and let the lane settle BEFORE opening — CardMenu closes on any
    // scroll while open (TCK-0045), so the automation's own auto-scroll
    // must not race the menu open. A real finger tap doesn't scroll.
    await kebab.scrollIntoViewIfNeeded();
    await page.waitForTimeout(150);
    await kebab.click();
    await page.getByTestId("card-menu-move").click();
    // MOB-0002 sits in idea; tap `todo` (the current status is disabled).
    await page.locator('[data-testid="card-menu-status"][data-status="todo"]').click();
    await expect(page.locator(r('[data-status="todo"] [data-id="MOB-0002"]'))).toBeVisible();
    await page.reload();
    await expect(page.locator(r('[data-status="todo"] [data-id="MOB-0002"]'))).toBeVisible();
    // State-neutral tail: back to idea through the same path.
    await kebab.scrollIntoViewIfNeeded();
    await page.waitForTimeout(150);
    await kebab.click();
    await page.getByTestId("card-menu-move").click();
    await page.locator('[data-testid="card-menu-status"][data-status="idea"]').click();
    await expect(page.locator(r('[data-status="idea"] [data-id="MOB-0002"]'))).toBeVisible();
  });

  test("stacked detail: the document leads; the edit-mode Save bar stays in the viewport", async ({
    page,
  }) => {
    await page.goto(r(`${base}/MOB/t/MOB-0001`));
    await expect(page.getByTestId("detail-title")).toHaveText("Mobile fixture one");

    // TCK-0090 (superseding TCK-0078 F8's metadata-first order): the
    // document renders ABOVE the sidebar on the stacked layout.
    const mainBox = await page.getByTestId("editor-tabs").boundingBox();
    const sideBox = await page.getByTestId("detail-sidebar").boundingBox();
    expect(mainBox).not.toBeNull();
    expect(sideBox).not.toBeNull();
    expect(mainBox!.y, "the document precedes metadata").toBeLessThan(sideBox!.y);

    // Edit mode: Save is visible without scrolling (the sticky bar, F8).
    await page.getByTestId("editor-edit").click();
    const save = await page.getByTestId("editor-save").boundingBox();
    expect(save).not.toBeNull();
    expect(save!.y).toBeGreaterThanOrEqual(0);
    expect(save!.y + save!.height).toBeLessThanOrEqual(845); // 844px viewport + 1px slack
    // Done (no edits) exits the editor cleanly — state-neutral.
    await page.getByTestId("editor-done").click();
    await expect(page.getByTestId("editor-split")).toHaveCount(0);
  });

  test("lane affordance on coarse pointers: snap + right-edge fade are present", async ({ page }) => {
    await page.goto(`${base}/MOB`);
    const lane = page.locator('[data-testid="board"] .columns').first();
    await expect(lane).toBeVisible();
    const styles = await lane.evaluate((el) => {
      const parent = el.parentElement;
      return {
        snap: getComputedStyle(el).scrollSnapType,
        fade: parent ? getComputedStyle(parent, "::after").backgroundImage : "none",
      };
    });
    expect(styles.snap).toContain("x");
    expect(styles.fade).toContain("gradient");
  });
});
