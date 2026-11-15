// Parent tickets e2e (TCK-0116) — MUTATING, so it runs against a SPAWNED
// `ticket serve` on a HERMETIC temp project (the board.spec pattern: a
// throwaway $HOME + registry, `ticket init KITE`, a CLI-seeded family);
// the dogfood project is never touched.
//
// Fixture: KITE-0001 "Parent feature" (todo) with children KITE-0002
// (todo), KITE-0003 (idea), KITE-0004 (done); KITE-0005 stands alone.
//
// Covers: the card anatomy (parent chip, k/n progress, the lasting
// mismatch badge — reached by a CLI move over SSE, the path that never
// toasts), a hinted menu move's toast (Undo + "Move P to S") and its fix,
// the detail RelationsPanel (Children n/m done, Parent row set/remove
// through the picker's Parent kind), the `?parent=` filter from the
// progress line (chip, count, Clear), and `New child` from the card menu
// (composer parent prefilled). Set TICKET_E2E_SHOTS=<dir> to also save
// review screenshots (board card, detail panel, toast; desktop + phone).

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { Ids, isTaskNew } from "./ids.ts";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");
// unique; see TCK-thyp
const port = Number(process.env.TICKET_E2E_PARENTS_PORT ?? 7897);
const base = `http://127.0.0.1:${port}`;

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);
const shots = process.env.TICKET_E2E_SHOTS ?? "";

if (!existsSync(bin)) throw new Error("parents e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("parents e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

async function shot(page: Page, name: string, target?: ReturnType<Page["locator"]>): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  const path = join(shots, `${name}.png`);
  if (target) await target.screenshot({ path });
  else await page.screenshot({ path });
}

test.describe("parent tickets (spawned server, hermetic KITE project)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;

  function cliRaw(args: string[]): string {
    return execFileSync(bin, args, {
      cwd: project,
      env: {
        ...process.env,
        HOME: home,
        TICKET_REGISTRY: join(home, "registry"),
        TICKET_EMBED_MODELS_DIR: join(home, "models"),
      },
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
    home = mkdtempSync(join(tmpdir(), "ticket-parents-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "KITE", "--path", project]);
    cli(["task", "new", "Parent feature", "--status", "todo"]); // KITE-0001
    cli(["task", "new", "Wire the parent chip", "--status", "todo", "--parent", r("KITE-0001")]); // 0002
    cli(["task", "new", "Progress line on parents", "--status", "idea", "--parent", r("KITE-0001")]); // 0003
    cli(["task", "new", "Store the edge", "--status", "done", "--parent", r("KITE-0001")]); // 0004
    cli(["task", "new", "Standalone chore", "--status", "todo"]); // 0005

    server = spawn(bin, ["serve", "--port", String(port), "--no-open"], {
      cwd: project,
      env: {
        ...process.env,
        HOME: home,
        TICKET_REGISTRY: join(home, "registry"),
        TICKET_EMBED_MODELS_DIR: join(home, "models"),
        TICKET_SPA_DIR: dist,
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

  test("cards: parent chip, progress, and the mismatch badge a CLI move brings over SSE", async ({ page }) => {
    await page.goto(`${base}/KITE`);
    const parent = page.locator(r('[data-testid="ticket-card"][data-id="KITE-0001"]'));
    await expect(parent.getByTestId("card-progress")).toContainText("1/3");
    await expect(parent.getByTestId("card-mismatch")).toHaveCount(0);
    const chip = page.locator(r('[data-id="KITE-0002"] [data-testid="card-parent"]'));
    await expect(chip).toContainText(r("KITE-0001"));
    await expect(chip).toHaveAttribute("title", r("Parent: KITE-0001 · Parent feature"));
    await expect(page.locator(r('[data-id="KITE-0005"] [data-testid="card-parent"]'))).toHaveCount(0);

    cli(["task", r("KITE-0002"), "move", "doing"]);
    await expect(parent.getByTestId("card-mismatch")).toContainText("doing", { timeout: 5000 });
    await shot(page, "board-desktop");
    await page.getByTestId("view-list").click();
    await expect(page.locator(r('[data-testid="board-list"] [data-id="KITE-0001"] [data-testid="card-mismatch"]'))).toBeVisible();
    await shot(page, "list-desktop");
    await page.getByTestId("view-board").click();
    await shot(page, "board-card-parent", parent);
    // Restore the fixture for the specs below.
    cli(["task", r("KITE-0002"), "move", "todo"]);
    await expect(parent.getByTestId("card-mismatch")).toHaveCount(0, { timeout: 5000 });
  });

  test("a hinted menu move toasts Undo + the fix; the fix moves the parent", async ({ page }) => {
    await page.goto(`${base}/KITE`);
    const child = page.locator(r('[data-testid="ticket-card"][data-id="KITE-0003"]'));
    await child.hover();
    await child.getByTestId("card-menu-button").click();
    await page.getByTestId("card-menu-move").click();
    await page.locator('[data-testid="card-menu-status"][data-status="doing"]').click();
    const toast = page.getByTestId("board-toast").filter({ hasText: r("KITE-0003 → doing") });
    await expect(toast).toContainText(r("its parent KITE-0001 is in todo."));
    await expect(toast).not.toContainText("ticket task");
    await expect(toast.getByRole("button")).toHaveText(["Undo", r("Move KITE-0001 to doing")]);
    await shot(page, "toast-desktop");
    await toast.getByTestId("toast-fix").click();
    await expect(page.locator(r('[data-status="doing"] [data-id="KITE-0001"]'))).toBeVisible();
    await expect(page.locator(r('[data-id="KITE-0001"] [data-testid="card-mismatch"]'))).toHaveCount(0);
  });

  test("detail: Children n/m done, mismatch banner fix, and the Parent row set/remove", async ({ page }) => {
    // Make the parent mismatch from the CLI (no toast path), then fix it
    // from the banner.
    cli(["task", r("KITE-0001"), "move", "backlog"]);
    await page.goto(r(`${base}/KITE/t/KITE-0001`));
    const panel = page.getByTestId("relations-panel");
    await expect(panel.getByTestId("relations-children-count")).toHaveText("1/3 done");
    await expect(panel.getByTestId("relations-child-chip")).toHaveCount(3);
    await expect(panel.getByTestId("parent-mismatch")).toContainText("Children suggest doing");
    await shot(page, "detail-panel-desktop", panel);
    await panel.getByTestId("parent-mismatch-fix").click();
    await expect(panel.getByTestId("parent-mismatch")).toHaveCount(0);
    // "Show children" lands on the board, filtered to this parent.
    await panel.getByTestId("relations-show-children").click();
    await expect(page).toHaveURL(new RegExp(`\\/KITE\\?parent=${ids.id("KITE-0001")}$`));
    await expect(page.getByTestId("filter-parent")).toContainText(r("Children of KITE-0001"));
    await expect(page.locator(r('[data-id="KITE-0005"]'))).toHaveCount(0);

    // Set KITE-0005's parent through the picker's Parent kind, then remove it.
    await page.goto(r(`${base}/KITE/t/KITE-0005`));
    const other = page.getByTestId("relations-panel");
    await other.getByTestId("relations-add").click();
    await other.getByTestId("relations-picker-kind").selectOption("parent");
    await other.getByTestId("relations-picker-search").fill(r("KITE-0001"));
    await other.locator(r('[data-testid="relations-picker-result"][data-id="KITE-0001"]')).click();
    await expect(other.getByTestId("relations-parent-chip")).toContainText(r("KITE-0001 · Parent feature"));
    await other.getByTestId("relations-parent-remove").click();
    await expect(other.getByTestId("relations-parent")).toHaveCount(0);
  });

  test("the progress line filters to the children; the chip and Clear undo it", async ({ page }) => {
    await page.goto(`${base}/KITE`);
    await page.locator(r('[data-id="KITE-0001"] [data-testid="card-progress"]')).click();
    await expect(page).toHaveURL(new RegExp(`parent=${ids.id("KITE-0001")}`));
    await expect(page.getByTestId("filter-parent")).toContainText(r("Children of KITE-0001"));
    await expect(page.getByTestId("filter-count")).toHaveText(/1 filter/);
    await expect(page.locator(r('[data-id="KITE-0005"]'))).toHaveCount(0);
    await expect(page.locator(r('[data-id="KITE-0002"]'))).toBeVisible();
    await page.reload();
    await expect(page.getByTestId("filter-parent")).toBeVisible();
    await page.getByTestId("filter-parent-clear").click();
    await expect(page).not.toHaveURL(/parent=/);
    await expect(page.locator(r('[data-id="KITE-0005"]'))).toBeVisible();
  });

  test("New child from the card menu opens the composer with the parent filled", async ({ page }) => {
    await page.goto(`${base}/KITE`);
    const parent = page.locator(r('[data-testid="ticket-card"][data-id="KITE-0001"]'));
    await parent.hover();
    await parent.getByTestId("card-menu-button").click();
    await page.getByTestId("card-menu-new-child").click();
    await expect(page.getByTestId("composer-parent")).toHaveValue(r("KITE-0001"));
    await page.getByTestId("composer-title").fill("A brand new child");
    await page.getByTestId("composer-title").press("Enter");
    // TCK-0128: the UI-created ticket's hash id comes from the toast.
    const toast = page.getByTestId("board-toast").filter({ hasText: /created KITE-/ });
    await expect(toast).toBeVisible();
    const created = /created (KITE-[0-9a-z]+)/.exec((await toast.textContent()) ?? "")?.[1];
    expect(created).toBeTruthy();
    expect(ids.learn(created!)).toBe("KITE-0006");
    await expect(page.locator(r('[data-id="KITE-0006"] [data-testid="card-parent"]'))).toContainText(r("KITE-0001"));
    await expect(parent.getByTestId("card-progress")).toContainText("1/4");
  });

  test("phone width: the card footer and the detail panel stay legible", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`${base}/KITE`);
    const parent = page.locator(r('[data-testid="ticket-card"][data-id="KITE-0001"]'));
    await expect(parent.getByTestId("card-progress")).toBeVisible();
    // Nothing in the card overflows its box horizontally.
    const overflow = await parent.evaluate((element) => element.scrollWidth - element.clientWidth);
    expect(overflow).toBeLessThanOrEqual(1);
    await parent.scrollIntoViewIfNeeded();
    await shot(page, "board-phone");
    // The list view's one-line rows carry the same chip / progress / badge.
    await page.getByTestId("view-list").click();
    await expect(page.locator(r('[data-testid="board-list"] [data-id="KITE-0001"] [data-testid="card-progress"]'))).toBeVisible();
    await shot(page, "list-phone");
    await page.getByTestId("view-board").click();
    await page.goto(r(`${base}/KITE/t/KITE-0001`));
    await expect(page.getByTestId("relations-children")).toBeVisible();
    await page.getByTestId("relations-children").scrollIntoViewIfNeeded();
    await shot(page, "detail-phone");
  });

  test("Set parent… from the card menu opens the peek's picker; the palette opens the parent", async ({ page }) => {
    await page.goto(`${base}/KITE`);
    const lone = page.locator(r('[data-testid="ticket-card"][data-id="KITE-0005"]'));
    await lone.hover();
    await lone.getByTestId("card-menu-button").click();
    await page.getByTestId("card-menu-set-parent").click();
    const peek = page.getByTestId("peek");
    await expect(peek.getByTestId("relations-picker-kind")).toHaveValue("parent");
    await peek.getByTestId("relations-picker-search").fill(r("KITE-0001"));
    await peek.locator(r('[data-testid="relations-picker-result"][data-id="KITE-0001"]')).click();
    await expect(peek.getByTestId("relations-parent-chip")).toContainText(r("KITE-0001"));
    await expect(page.locator(r('[data-id="KITE-0005"] [data-testid="card-parent"]'))).toContainText(r("KITE-0001"));

    await page.goto(r(`${base}/KITE/t/KITE-0005`));
    await expect(page.getByTestId("relations-parent-chip")).toBeVisible();
    await page.keyboard.press("Control+k");
    await page.getByTestId("palette-input").fill("open parent");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(new RegExp(`\\/KITE\\/t\\/${ids.id("KITE-0001")}$`));
    cli(["task", r("KITE-0005"), "link", "remove", "parent", r("KITE-0001")]);
  });
});
