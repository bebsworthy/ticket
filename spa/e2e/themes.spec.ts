// Themes + links e2e (TCK-0028) — on a SPAWNED `ticket serve` over a
// HERMETIC temp project (same shape as e2e/board.spec.ts and
// e2e/editor.spec.ts; never the dogfood repo): the theme manager (create
// with live slug preview, edit modal, delete confirm + 409 guard), the
// slug-preview PARITY acceptance (20 gnarly names: client preview ==
// server-assigned slug, refusals refused on both sides, collisions
// 409 with the derived slug taken), rename-reflects-in-board-chips over
// SSE (no reload), the chain line on a 4-deep fixture (absent when
// unblocked), the picker upgrades (debounce network-count, keyboard
// selection, per-kind duplicate/self exclusion, tombstoned rows), and the
// cycle banner golden-matched against the CLI's own warning bytes.

import { execFileSync, spawn, type ChildProcess } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test, type Page } from "@playwright/test";
import { Ids, isTaskNew } from "./ids.ts";

const here = dirname(fileURLToPath(import.meta.url)); // spa/e2e
const repoRoot = resolve(here, "..", "..");
const dist = join(repoRoot, "crates", "ticket", "spa", "dist");
const bin = join(repoRoot, "target", "debug", "ticket");
const port = Number(process.env.TICKET_E2E_THEMES_PORT ?? 7889);
const base = `http://127.0.0.1:${port}`;

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);

if (!existsSync(bin)) throw new Error("themes e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("themes e2e needs `npm run build` first");

test.describe.configure({ mode: "serial" });

test.describe("themes + links (spawned server, hermetic temp project)", () => {
  let home = "";
  let project = "";
  let server: ChildProcess;
  /** The CLI's own cycle-warning bytes on this world (the golden string). */
  let cliCycleWarning = "";

  function cliRaw(args: string[], options: { json?: boolean } = {}): string {
    return execFileSync(
      bin,
      options.json ? ["--json", ...args] : args,
      {
        cwd: project,
        env: { ...process.env, HOME: home },
        encoding: "utf8",
        stdio: ["pipe", "pipe", "pipe"],
      },
    );
  }

  function cli(args: string[], options: { json?: boolean } = {}): string {
    const out = cliRaw(ids.args(args), options);
    if (isTaskNew(args)) ids.learnOutput(out);
    return out;
  }

  test.beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), "ticket-themes-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "THM", "--path", project]);

    // THM-0001 rides the SEEDED web-ui theme (delete-refusal referrer).
    cli(["task", "new", "Theme user", "--status", "todo", "--theme", "web-ui"]); // THM-0001
    cli(["task", "new", "Unblocked work", "--status", "todo"]); // THM-0002
    // The 4-deep chain fixture: THM-0006 ← THM-0005 ← THM-0004 ← THM-0003.
    cli(["task", "new", "Chain root", "--status", "todo"]); // THM-0003
    cli(["task", "new", "Chain mid", "--status", "todo"]); // THM-0004
    cli(["task", "new", "Chain inner", "--status", "todo"]); // THM-0005
    cli(["task", "new", "Chain leaf", "--status", "todo"]); // THM-0006
    cli(["task", r("THM-0006"), "link", "add", "blocked-by", r("THM-0005")]);
    cli(["task", r("THM-0005"), "link", "add", "blocked-by", r("THM-0004")]);
    cli(["task", r("THM-0004"), "link", "add", "blocked-by", r("THM-0003")]);
    // The cycle pair: THM-0008 blocks THM-0007 (a DAG); the golden capture
    // closes + reopens the cycle via the CLI below.
    cli(["task", "new", "Cycle A", "--status", "todo"]); // THM-0007
    cli(["task", "new", "Cycle B", "--status", "todo"]); // THM-0008
    cli(["task", r("THM-0008"), "link", "add", "blocks", r("THM-0007")]);
    // The golden: the CLI closes the cycle ONCE on this world (same ids the
    // UI will re-close after the remove) — its warning line is the banner's
    // byte-truth.
    const closed = JSON.parse(cli(["task", r("THM-0007"), "link", "add", "blocks", r("THM-0008")], { json: true })) as {
      data: { warning?: string };
    };
    cliCycleWarning = closed.data.warning ?? "";
    // TCK-0128: the cycle is reported from its smallest id (hash order now).
    const [low, high] = [ids.id("THM-0007"), ids.id("THM-0008")].sort();
    expect(cliCycleWarning).toContain(`⚠ blocks cycle detected: ${low} → ${high} → ${low}`);
    cli(["task", r("THM-0007"), "link", "remove", "blocks", r("THM-0008")]); // reopen for the UI
    // A tombstoned web-ui referrer: usage stays 1, the guard number is 2.
    cli(["task", "new", "Dead theme user", "--status", "todo", "--theme", "web-ui"]); // THM-0009
    cli(["task", r("THM-0009"), "delete"]);
    // The tombstoned PICKER row (surfaced by the exact-id probe).
    cli(["task", "new", "Ghost candidate", "--status", "todo"]); // THM-0010
    cli(["task", r("THM-0010"), "delete"]);

    server = spawn(bin, ["serve", "--port", String(port), "--no-open"], {
      cwd: project,
      env: { ...process.env, HOME: home, TICKET_SPA_DIR: dist },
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

  // --- the slug-preview parity acceptance (20 fixture names) ------------------------

  interface ParityCase {
    name: string;
    kind: "create" | "collision" | "refused";
  }

  const PARITY_NAMES: ParityCase[] = [
    { name: "Operations", kind: "create" },
    { name: "Web UI", kind: "collision" }, // the seeded web-ui
    { name: "  Core--Storage!!  ", kind: "create" },
    { name: "Deploy 😀 Pipeline", kind: "create" },
    { name: "Café Plans", kind: "create" },
    { name: "İstanbul Ops", kind: "create" },
    { name: "ALL CAPS NAME", kind: "create" },
    { name: "snake_case_theme", kind: "create" },
    { name: "spaces   everywhere", kind: "create" },
    { name: "Numbers 123 456", kind: "create" },
    { name: "----dashes----", kind: "create" },
    { name: "Σ Operations", kind: "collision" }, // folds onto "operations"
    { name: "STORAGE", kind: "collision" }, // case-fold collision with the seed
    { name: "a".repeat(33), kind: "refused" }, // over SLUG_MAX
    { name: "!!!", kind: "refused" }, // nothing after folding
    { name: "日本語テーマ", kind: "refused" }, // CJK folds to nothing
    { name: "   ", kind: "refused" }, // blank
    { name: "Trailing space name ", kind: "create" },
    { name: "Ünïcödé Mîx", kind: "create" },
    { name: "x", kind: "create" },
  ];

  test("slug preview == server derivation over 20 fixture names (create / collision / refusal)", async ({ page }) => {
    await page.goto(`${base}/THM/themes`);
    await expect(page.getByTestId("themes-table")).toBeVisible();
    const name = page.getByTestId("theme-create-name");
    const preview = page.getByTestId("theme-slug-preview");
    const submit = page.getByTestId("theme-create-submit");

    for (const fixture of PARITY_NAMES) {
      await name.fill(fixture.name);
      if (fixture.kind === "refused") {
        // The twin refuses BEFORE the round-trip…
        // TCK-0036 T1: the form speaks UI, not flags — a BLANK name is
        // at rest (no red), everything else gets honest inline guidance.
        await expect(submit).toBeDisabled();
        if (fixture.name.trim().length === 0) {
          await expect(preview.locator(".error")).toHaveCount(0);
        } else {
          await expect(preview.locator(".error")).toContainText(
            /needs at least one letter|exceed 32 characters|cannot derive/,
          );
        }
        // …and the server refuses the same name (both sides refuse).
        const response = await page.request.post(`${base}/api/themes`, {
          headers: { "X-Ticket-Project": "THM" },
          data: { name: fixture.name },
        });
        expect(response.status()).toBe(422);
        continue;
      }
      // Clean derivation: the preview slug is the twin's output…
      await expect(preview.locator("code")).toBeVisible();
      const slug = (await preview.locator("code").textContent())?.trim() ?? "";
      expect(slug.length).toBeGreaterThan(0);
      await submit.click();
      if (fixture.kind === "create") {
        // …and the SERVER assigns exactly those bytes (the parity spine).
        // TCK-0035 T2: fresh themes start UNUSED — unfold the group when
        // the row is not already inline.
        const row = page.locator(`[data-testid="themes-row"][data-slug="${slug}"]`);
        if ((await row.count()) === 0) {
          const toggle = page.getByTestId("themes-unused-toggle");
          if ((await toggle.count()) === 1 && !(await toggle.innerText()).includes("\u25be")) {
            await toggle.click(); // only when still folded (\u25be means open)
          }
        }
        await expect(row).toBeVisible();
        await expect(page.getByTestId("theme-create-error")).toHaveCount(0);
      } else {
        // Collision: the derived slug already exists (the derivation
        // MATCHED — that is why it collided) and the server refuses 409.
        await expect(page.getByTestId("theme-create-error")).toBeVisible({ timeout: 5000 });
        await expect(page.getByTestId("theme-create-error")).toContainText(/already exists|conflict|similar/i);
        await expect(page.locator(`[data-testid="themes-row"][data-slug="${slug}"]`)).toHaveCount(1);
      }
    }
  });

  // --- the theme manager CRUD --------------------------------------------------------

  test("create → table row with usage 0; edit modal renames display fields, slug immutable; delete cleans up", async ({ page }) => {
    await page.goto(`${base}/THM/themes`);
    await expect(page.getByTestId("themes-table")).toBeVisible();

    await page.getByTestId("theme-create-name").fill("Ops Backend");
    await page.getByTestId("theme-create-description").fill("the ops surface");
    // TCK-0100: the hex field lives behind "Custom…".
    await expect(page.getByTestId("theme-create-color")).toHaveCount(0);
    await page.getByTestId("theme-create-color-custom").click();
    await page.getByTestId("theme-create-color").fill("#9ece6a");
    await expect(page.getByTestId("theme-slug-preview").locator("code")).toHaveText("ops-backend");
    await page.getByTestId("theme-create-submit").click();
    const row = page.locator('[data-testid="themes-row"][data-slug="ops-backend"]');
    if ((await row.count()) === 0) {
      const toggle = page.getByTestId("themes-unused-toggle");
      if ((await toggle.count()) === 1 && !(await toggle.innerText()).includes("\u25be")) {
        await toggle.click();
      }
    }
    await expect(row).toBeVisible();
    await expect(row.getByTestId("theme-usage")).toHaveText("0");
    await expect(row.getByTestId("theme-swatch")).toHaveAttribute("style", /rgb\(158, 206, 106\)/);

    // Edit: display fields only; the slug row is read-only with the tooltip.
    await row.getByTestId("theme-edit").click();
    const modal = page.getByTestId("theme-edit-modal");
    await expect(modal).toBeVisible();
    await expect(modal.getByTestId("theme-edit-slug")).toHaveText("ops-backend");
    await expect(modal.getByTestId("theme-edit-slug")).toHaveAttribute(
      "title",
      "stable identity — references keep working across renames",
    );
    await modal.getByTestId("theme-edit-name").fill("Ops Backend Team");
    // A non-preset color opens the edit modal with its hex field showing.
    await modal.getByTestId("theme-edit-color").fill("#f7768e");
    await modal.getByTestId("theme-edit-save").click();
    await expect(modal).toHaveCount(0);
    await expect(row.getByTestId("theme-name")).toContainText("Ops Backend Team");
    await expect(row).toHaveAttribute("data-slug", "ops-backend"); // rename-safe
    await page.reload();
    const reloaded = page.locator('[data-testid="themes-row"][data-slug="ops-backend"]');
    if ((await reloaded.count()) === 0) {
      const toggle = page.getByTestId("themes-unused-toggle");
      if ((await toggle.count()) === 1 && !(await toggle.innerText()).includes("\u25be")) {
        await toggle.click();
      }
    }
    await expect(reloaded.getByTestId("theme-name")).toContainText("Ops Backend Team");

    // Delete on an unreferenced theme lands.
    await page.locator('[data-testid="themes-row"][data-slug="ops-backend"]').getByTestId("theme-delete").click();
    const confirm = page.getByTestId("theme-delete-modal");
    await expect(confirm).toBeVisible();
    await expect(confirm.getByTestId("theme-delete-confirm-empty")).toBeVisible();
    await confirm.getByTestId("theme-delete-confirm").click();
    await expect(confirm).toHaveCount(0);
    await expect(page.locator('[data-testid="themes-row"][data-slug="ops-backend"]')).toHaveCount(0);
    await page.reload();
    await expect(page.locator('[data-testid="themes-row"][data-slug="ops-backend"]')).toHaveCount(0);
  });

  test("usage counts live refs only; delete of a referenced theme is refused with the guard's list + guidance", async ({ page }) => {
    await page.goto(`${base}/THM/themes`);
    const row = page.locator('[data-testid="themes-row"][data-slug="web-ui"]');
    await expect(row.getByTestId("theme-usage")).toHaveText("1"); // the tombstoned THM-0009 does not count
    await expect(row.getByTestId("theme-usage")).toHaveAttribute("title", /2/); // guard number keeps it

    await row.getByTestId("theme-delete").click();
    const confirm = page.getByTestId("theme-delete-modal");
    await expect(confirm).toBeVisible();
    // The confirm step fetched the LIVE referencer first (THM-0001 only).
    await expect(confirm.getByTestId("theme-delete-confirm-list")).toContainText("1 ticket(s)");
    const liveLink = confirm.locator('[data-testid="theme-referrers"] a');
    await expect(liveLink).toHaveAttribute("href", r("/THM/t/THM-0001"));
    await confirm.getByTestId("theme-delete-confirm").click();

    // The 409: the authoritative list (tombstones included) + guidance.
    const refused = page.getByTestId("theme-delete-refused");
    await expect(refused).toBeVisible();
    await expect(refused).toContainText("remove references first or reassign via ticket edits");
    const referrers = refused.locator('[data-testid="theme-referrers"] li');
    await expect(referrers).toHaveCount(2); // THM-0001 (live) + THM-0009 (tombstoned)
    // Order follows the (random, TCK-0128) ids: match the live link by href.
    await expect(
      refused.locator(`[data-testid="theme-referrers"] a[href="${r("/THM/t/THM-0001")}"]`),
    ).toHaveCount(1);
    // The row survives.
    await expect(page.locator('[data-testid="themes-row"][data-slug="web-ui"]')).toBeVisible();
  });

  test("theme rename reflects in board chips over SSE (no reload)", async ({ page, browser }) => {
    const context2 = await browser.newContext();
    const page2 = await context2.newPage();
    try {
      await page.goto(`${base}/THM`);
      const chip = page.locator(r('[data-id="THM-0001"] [data-testid="theme-chip"]'));
      await expect(chip).toBeVisible();
      await expect(chip).toHaveText("Web UI");

      await page2.goto(`${base}/THM/themes`);
      const row = page2.locator('[data-testid="themes-row"][data-slug="web-ui"]');
      await row.getByTestId("theme-edit").click();
      const modal = page2.getByTestId("theme-edit-modal");
      await modal.getByTestId("theme-edit-name").fill("Web Interface");
      await modal.getByTestId("theme-edit-save").click();
      await expect(modal).toHaveCount(0);

      // Board tab: the chip relabels via the SSE theme event + refetch —
      // no reload, and the ticket's stored theme (the slug) never moved.
      await expect(chip).toHaveText("Web Interface", { timeout: 4000 });
      await expect(chip).toHaveAttribute("data-slug", "web-ui");
      await expect(chip).toHaveAttribute("title", "web-ui");
    } finally {
      await context2.close();
    }
  });

  // --- the chain line ------------------------------------------------------------------

  test("detail sidebar: the transitive chain line on the 4-deep fixture, absent when unblocked", async ({ page }) => {
    await page.goto(r(`${base}/THM/t/THM-0006`));
    await expect(page.getByTestId("chain-line")).toHaveText(
      r("blocked by THM-0005 ← THM-0004 ← THM-0003"),
    );
    // The chain API shape, pinned alongside the UI:
    const response = await page.request.get(r(`${base}/api/tasks/THM-0006/chain`), {
      headers: { "X-Ticket-Project": "THM" },
    });
    expect(response.status()).toBe(200);
    expect(await response.json()).toEqual({
      ok: true,
      data: { id: r("THM-0006"), chain: [r("THM-0005"), r("THM-0004"), r("THM-0003")] },
    });

    await page.goto(r(`${base}/THM/t/THM-0002`));
    await expect(page.getByTestId("relations-panel")).toBeVisible();
    await expect(page.getByTestId("chain-line")).toHaveCount(0);
  });

  // --- the picker upgrades ---------------------------------------------------------------

  test("picker: debounced search bounds the request count (no storm)", async ({ page }) => {
    await page.goto(r(`${base}/THM/t/THM-0002`));
    await page.getByTestId("relations-add").click();
    const search = page.getByTestId("relations-picker-search");
    await expect(page.getByTestId("relations-picker-results")).toBeVisible();
    await page.waitForTimeout(400); // the openPicker("") burst settles
    let requests = 0;
    const onRequest = (request: { url: () => string }): void => {
      if (request.url().includes("/api/tasks?")) requests += 1;
    };
    page.on("request", onRequest);
    // Six keystrokes inside one 200 ms window.
    await search.pressSequentially("Chain", { delay: 40 });
    await page.waitForTimeout(80);
    expect(requests).toBe(0); // nothing until the window closes
    await page.waitForTimeout(400);
    expect(requests).toBe(2); // ONE search: the open + closed group pair
    page.off("request", onRequest);
  });

  test("picker: keyboard selection adds the highlighted row; self + per-kind duplicates excluded; tombstones dimmed", async ({ page }) => {
    await page.goto(r(`${base}/THM/t/THM-0002`));
    await page.getByTestId("relations-add").click();
    const search = page.getByTestId("relations-picker-search");

    // Keyboard over the filtered list: type "Chain" — the four chain
    // tickets, in creation order (TCK-0128: `created_at`, then the hash id,
    // so same-second siblings follow id order) — arrow down to THM-0004,
    // enter.
    await search.fill("Chain");
    await page.waitForTimeout(400);
    const results = page.getByTestId("relations-picker-result");
    await expect(results).toHaveCount(4);
    const order = await results.evaluateAll((els) => els.map((el) => el.getAttribute("data-id") ?? ""));
    expect([...order].sort()).toEqual(
      [r("THM-0003"), r("THM-0004"), r("THM-0005"), r("THM-0006")].sort(),
    );
    await expect(results.first()).toHaveClass(/active/);
    for (let step = 0; step < order.indexOf(r("THM-0004")); step += 1) await search.press("ArrowDown");
    await expect(page.locator('[data-testid="relations-picker-result"].active')).toHaveAttribute("data-id", r("THM-0004"));
    await search.press("Enter");
    await expect(page.getByTestId("relations-blocks").locator(r('[data-testid="relations-chip"][data-id="THM-0004"]'))).toBeVisible();

    // Per-kind duplicates: THM-0002 now blocks THM-0004 — as `blocks` it is
    // disabled, as `related` the same id stays selectable (cross-kind adds
    // are how cycles close).
    await page.getByTestId("relations-add").click();
    await page.getByTestId("relations-picker-kind").selectOption("blocks");
    await search.fill(r("THM-0004"));
    await page.waitForTimeout(400);
    await expect(page.locator(r('[data-testid="relations-picker-result"][data-id="THM-0004"]'))).toBeDisabled();
    await expect(page.locator(r('[data-testid="relations-picker-result"][data-id="THM-0004"]'))).toHaveAttribute(
      "title",
      "already linked as blocks",
    );
    await page.getByTestId("relations-picker-kind").selectOption("related");
    await expect(page.locator(r('[data-testid="relations-picker-result"][data-id="THM-0004"]'))).toBeEnabled();
    // Self is excluded with its own hint.
    await search.fill(r("THM-0002"));
    await page.waitForTimeout(400);
    await expect(page.locator(r('[data-testid="relations-picker-result"][data-id="THM-0002"]'))).toBeDisabled();
    await expect(page.locator(r('[data-testid="relations-picker-result"][data-id="THM-0002"]'))).toHaveAttribute(
      "title",
      "this ticket",
    );
    // A tombstoned id (the exact-id probe surfaces it): dimmed, unselectable.
    await search.fill(r("THM-0010"));
    await page.waitForTimeout(400);
    const ghost = page.locator(r('[data-testid="relations-picker-result"][data-id="THM-0010"]'));
    await expect(ghost).toBeVisible();
    await expect(ghost).toBeDisabled();
    await expect(ghost).toHaveAttribute("title", /restore it first/);
    await expect(ghost).toContainText("(deleted)");
    // Clean up the keyboard-added edge so later tests see a stable panel.
    await page.locator(r('[data-testid="relations-remove"][data-id="THM-0004"]')).click();
    await expect(page.getByTestId("relations-blocks").locator('[data-testid="relations-chip"]')).toHaveCount(0);
  });

  test("closing a cycle from the picker renders the CLI's warning bytes VERBATIM (golden)", async ({ page }) => {
    test.skip(cliCycleWarning === "", "golden string missing");
    await page.goto(r(`${base}/THM/t/THM-0007`));
    await page.getByTestId("relations-add").click();
    await page.getByTestId("relations-picker-kind").selectOption("blocks");
    const search = page.getByTestId("relations-picker-search");
    await search.type(r("THM-0008"));
    await page.waitForTimeout(400);
    await page.locator(r('[data-testid="relations-picker-result"][data-id="THM-0008"]')).click();
    // Byte-verbatim against the CLI's own line on the SAME world+ids.
    await expect(page.getByTestId("cycle-warning-text")).toHaveText(cliCycleWarning);
    // Dismissable.
    await page.getByTestId("cycle-warning-dismiss").click();
    await expect(page.getByTestId("cycle-warning")).toHaveCount(0);
  });
  // --- TCK-0100: colors + the in-use link -------------------------------------------

  test("TCK-0100: a create with no chosen color gets the least-used preset", async ({ page }) => {
    await page.goto(`${base}/THM/themes`);
    await expect(page.getByTestId("themes-table")).toBeVisible();
    await page.getByTestId("theme-create-name").fill("Auto Hue");
    await expect(page.getByTestId("theme-create-color-auto")).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByTestId("theme-chip-preview")).toContainText("(auto color)");
    await page.getByTestId("theme-create-submit").click();
    await expect(page.getByTestId("theme-create-name")).toHaveValue("");
    const listed = JSON.parse(cli(["theme", "list"], { json: true })) as {
      data: Array<{ slug: string; color: string | null }>;
    };
    const auto = listed.data.find((row) => row.slug === "auto-hue");
    expect(auto?.color).toMatch(/^#[0-9a-f]{6}$/);
    expect(["#0969da", "#7aa2f7", "#1a7f37", "#bf8700", "#cf222e", "#8250df", "#57606a", "#0ea5a4"]).toContain(
      auto?.color,
    );
  });

  test("TCK-0100: the In use count routes to the board filtered by that theme", async ({ page }) => {
    await page.goto(`${base}/THM/themes`);
    const row = page.locator('[data-testid="themes-row"][data-slug="web-ui"]');
    await expect(row.getByTestId("theme-usage")).toHaveAttribute("href", "/THM?theme=web-ui");
    await row.getByTestId("theme-usage").click();
    await expect(page.getByTestId("board")).toBeVisible();
    expect(new URL(page.url()).search).toBe("?theme=web-ui");
    await expect(page.getByTestId("filter-theme")).toHaveValue("web-ui");
    await expect(page.locator(r('[data-testid="ticket-card"][data-id="THM-0001"]'))).toBeVisible();
    await expect(page.locator(r('[data-testid="ticket-card"][data-id="THM-0002"]'))).toHaveCount(0);
  });

  test("TCK-0100: Assign colors is explicit — loading changes nothing; one click colors every uncolored theme", async ({ page }) => {
    cli(["theme", "add", "Bare Theme"]); // uncolored by construction (CLI default)
    const before = JSON.parse(cli(["theme", "list"], { json: true })) as {
      data: Array<{ slug: string; color: string | null }>;
    };
    const uncolored = before.data.filter((row) => !row.color).length;
    expect(uncolored).toBeGreaterThan(0);
    await page.goto(`${base}/THM/themes`);
    const assign = page.getByTestId("themes-assign-colors");
    await expect(assign).toBeVisible();
    await page.waitForTimeout(300);
    // Nothing was recolored on load.
    const onLoad = JSON.parse(cli(["theme", "list"], { json: true })) as {
      data: Array<{ slug: string; color: string | null }>;
    };
    expect(onLoad.data.filter((row) => !row.color).length).toBe(uncolored);

    await assign.click();
    await expect(assign).toHaveCount(0, { timeout: 15_000 });
    const after = JSON.parse(cli(["theme", "list"], { json: true })) as {
      data: Array<{ slug: string; color: string | null }>;
    };
    expect(after.data.every((row) => typeof row.color === "string" && row.color.length > 0)).toBe(true);
    // Already-colored themes kept their colors.
    for (const row of before.data.filter((entry) => entry.color)) {
      expect(after.data.find((entry) => entry.slug === row.slug)?.color).toBe(row.color);
    }
  });
});
