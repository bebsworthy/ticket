// Editor e2e (TCK-0025) — the MUTATING half for the detail editor, on a
// SPAWNED `ticket serve` over a HERMETIC temp project (never the dogfood
// repo; same shape as e2e/board.spec.ts): a throwaway $HOME, a seeded
// fixture, the built debug binary serving the BUILT dist.
//
// Covers:
//  - round-trip: a draft (typed markdown incl. a fenced block + Tab-key
//    insert) saves and reloads byte-equal CANONICAL (asserted via API GET
//    against the expected canonical string) with a matching preview; the
//    CRLF/BOM/trailing-newline canonicalization proof goes through the
//    localStorage crash guard — the DOM textarea API value NORMALIZES
//    CRLF on every read (HTML spec), so no typed/pasted CRLF can ever
//    reach the draft state from the textarea itself.
//  - external change: a CLI-subprocess desc write while the pane is dirty
//    → the SSE banner, draft intact, reload-sources adopts; the sidebar
//    revision is live throughout.
//  - the save toast surfaces the re-anchor counts (fixture ticket has a
//    comment anchored to the edited doc).
//  - the relations picker add/remove, reflected in the panel AND in the
//    other tab's board badge via SSE.
//  - the dirty guards (tab switch + route leave, native confirm).
//  - esc (detail) — back to the board, dirty-guarded, picker deferred
//    (TCK-0048).
//  - TCK-0099: the breadcrumb + active Board nav, the sticky doc toolbar
//    and sticky sidebar on a long spec, `e` to edit, the soft-wrapping
//    source, the Details disclosure.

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
const port = Number(process.env.TICKET_E2E_EDITOR_PORT ?? 7888);
const base = `http://127.0.0.1:${port}`;

// TCK-0128: placeholder ids (`./ids.ts`) — `XXX-000N` = the Nth ticket created.
const ids = new Ids();
const r = (text: string): string => ids.real(text);

if (!existsSync(bin)) throw new Error("editor e2e needs `cargo build` first");
if (!existsSync(join(dist, "index.html"))) throw new Error("editor e2e needs `npm run build` first");

/** The client canonicalizer's expectation (TCK-0005: CRLF/CR → LF, strip a
 * leading BOM, exactly one trailing LF, empty stays empty). */
function canonical(text: string): string {
  let out = text.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  if (out.startsWith("﻿")) out = out.slice(1);
  out = out.replace(/\n+$/, "");
  return out === "" ? "" : `${out}\n`;
}

test.describe.configure({ mode: "serial" });

test.describe("editor (spawned server, hermetic temp project)", () => {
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

  /** API GET of a served desc (byte-assertions against the real server). */
  async function descGet(id: string): Promise<{ hash: string; content: string }> {
    const response = await fetch(`${base}/api/projects/EDT/tasks/${id}/desc`);
    expect(response.ok).toBeTruthy();
    const body = (await response.json()) as { data: { hash: string; content: string } };
    return body.data;
  }

  test.beforeAll(async () => {
    home = mkdtempSync(join(tmpdir(), "ticket-editor-e2e-home-"));
    project = join(home, "proj");
    mkdirSync(project, { recursive: true });
    cli(["init", "EDT", "--path", project]);

    cli(["task", "new", "Round trip target", "--status", "todo"]); // EDT-0001
    cli(["task", "new", "Comment host", "--status", "todo"]); // EDT-0002
    cli(["task", "new", "Link source", "--status", "todo"]); // EDT-0003
    cli(["task", "new", "Link target", "--status", "todo"]); // EDT-0004
    // EDT-0002 carries a comment anchored to desc line 5 — the re-anchor
    // report the save toast must surface.
    cli(["task", r("EDT-0002"), "desc", "set"], {
      input: "# Comment host\n\nLine A above the anchor.\n\nThe anchored sentence lives here.\n\nAfter line.\n",
    });
    cli(
      ["task", r("EDT-0002"), "comment", "add", "--target", "desc", "--from", "L5-C1", "--to", "L5-C34"],
      { input: "Please double-check this sentence." },
    );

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

  test("round-trip: typed markdown (fence + Tab) then a CRLF/BOM draft — server holds the exact canonical bytes", async ({
    page,
    request,
  }) => {
    await page.goto(r(`${base}/EDT/t/EDT-0001`));
    // D4 (TCK-0035): read by default — open an explicit edit session.
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await expect(source).toBeVisible();
    await expect(page.getByTestId("editor-save")).toBeDisabled(); // clean on load

    // Typed/filled markdown incl. a fenced code block; Tab inserts a tab.
    const typed = "# Edited\n\nintro\n\n```rust\nfn main() {}\n```\n";
    await source.fill(typed);
    await source.press("Tab"); // caret at end → one trailing tab byte
    await expect(page.getByTestId("editor-save")).toBeEnabled();
    await page.getByTestId("editor-save").click();
    const toast = page.getByTestId("editor-toast");
    await expect(toast.first()).toContainText("desc: ");

    const expectedTyped = canonical(`${typed}\t`);
    const served = await descGet(r("EDT-0001"));
    expect(served.content).toBe(expectedTyped); // byte-equal canonical
    // D4: save returned to read; re-enter the session to eyeball the
    // rendered canonical fence in the split preview.
    await page.getByTestId("editor-edit").click();
    await expect(page.getByTestId("editor-preview").locator("pre code")).toHaveText("fn main() {}");
    await page.reload();
    await page.getByTestId("editor-edit").click(); // D4: reload returns to read
    await expect(page.getByTestId("editor-source")).toHaveValue(expectedTyped);
    await expect(page.getByTestId("editor-save")).toBeDisabled();

    // The CRLF/BOM/trailing-newline proof, injected through the crash
    // guard (the textarea's API value can never carry CRLF — see header).
    const dirty = "﻿CRLF\r\nlines\r\n\r\n\n\n";
    await page.evaluate(
      ([key, draft]) => {
        localStorage.setItem(key!, draft!);
      },
      [r("ticket.spa.draft.EDT-0001.desc"), dirty],
    );
    await page.reload();
    // The dirty crash guard FORCES the editor back open (D4 guarantee).
    await expect(page.getByTestId("editor-source")).toBeVisible({ timeout: 5000 });
    await expect(page.getByTestId("editor-save")).toBeEnabled();
    await expect(page.getByTestId("editor-preview").locator(".md-render")).toContainText("CRLF");
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("editor-toast").first()).toContainText("desc: ");
    const servedCanonical = await descGet(r("EDT-0001"));
    expect(servedCanonical.content).toBe("CRLF\nlines\n"); // exactly the twin's bytes
    await page.reload();
    await page.getByTestId("editor-edit").click();
    await expect(page.getByTestId("editor-source")).toHaveValue("CRLF\nlines\n");
    await expect(page.getByTestId("editor-save")).toBeDisabled();
  });

  test("external CLI write while dirty: banner + draft intact; reload sources adopts; sidebar stays live", async ({
    page,
  }) => {
    await page.goto(r(`${base}/EDT/t/EDT-0001`));
    // D4 (TCK-0035): read by default — open an explicit edit session.
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await expect(source).toBeVisible();
    const revBefore = await page.getByTestId("meta-revision").textContent();

    await source.fill("my precious local draft\n");
    await expect(page.getByTestId("editor-save")).toBeEnabled();

    // A CLI subprocess rewrites the same document (cross-process SSE).
    cli(["task", r("EDT-0001"), "desc", "set"], { input: "external rewrite\n" });

    const banner = page.getByTestId("external-change");
    await expect(banner).toBeVisible({ timeout: 4000 });
    await expect(source).toHaveValue("my precious local draft\n"); // untouched
    // The sidebar refetched with the external write (always live).
    await expect
      .poll(async () => page.getByTestId("meta-revision").textContent(), { timeout: 4000 })
      .not.toBe(revBefore);

    await page.getByTestId("editor-reload").click();
    await expect(source).toHaveValue("external rewrite\n"); // adopted
    await expect(banner).toHaveCount(0);
    await expect(page.getByTestId("editor-save")).toBeDisabled();
  });

  test("saving a doc a comment anchors to shows the re-anchor counts (⌘S)", async ({
    page,
    request,
  }) => {
    await page.goto(r(`${base}/EDT/t/EDT-0002`));
    await page.getByTestId("editor-edit").click(); // D4: read by default
    const source = page.getByTestId("editor-source");
    await expect(source).toBeVisible();
    const revBefore = await page.getByTestId("meta-revision").textContent();
    const current = (await descGet(r("EDT-0002"))).content;
    // Insert a paragraph ABOVE the anchored sentence (line 5) — the anchor
    // must shift (exact re-anchor, no drift).
    const edited = current.replace(
      "Line A above the anchor.\n",
      "Line A above the anchor.\n\nInserted by e2e.\n",
    );
    await source.fill(edited);
    await page.keyboard.press("ControlOrMeta+s"); // the keyboard save path
    await expect(page.getByTestId("editor-toast").first()).toContainText(
      "desc: 7 → 9 lines",
    );
    await expect(page.getByTestId("editor-toast").first()).toContainText(
      "comments: 1 re-anchored (0 fuzzy), 0 drifted",
    );
    // The served bytes are canonical and the revision/hash display moved.
    expect((await descGet(r("EDT-0002"))).content).toBe(edited);
    await expect
      .poll(async () => page.getByTestId("meta-revision").textContent())
      .not.toBe(revBefore);
    // D4: the successful ⌘S lands back on the read view.
    await expect(page.getByTestId("editor-read")).toBeVisible();
  });

  test("relations picker add/remove reflected in the panel and the board badge (SSE)", async ({
    page,
    browser,
  }) => {
    const context2 = await browser.newContext();
    const page2 = await context2.newPage();
    try {
      // The other tab watches the board BEFORE the mutation. (EDT-0003
      // blocks EDT-0004, so the blocked indicator belongs to EDT-0004.)
      await page2.goto(`${base}/EDT`);
      const boardCard = page2.locator(r('[data-id="EDT-0004"]'));
      await expect(boardCard).toBeVisible();
      await expect(boardCard.locator('[data-testid="blocked-indicator"]')).toHaveCount(0);

      await page.goto(r(`${base}/EDT/t/EDT-0003`));
      await page.getByTestId("relations-add").click();
      await page.getByTestId("relations-picker-kind").selectOption("blocks");
      const search = page.getByTestId("relations-picker-search");
      await search.fill(r("EDT-0004")); // id-shaped needle (the exact-id probe)
      await page
        .getByTestId("relations-picker-result")
        .filter({ hasText: r("EDT-0004") })
        .first()
        .click();

      // The panel shows the chip…
      await expect(
        page.getByTestId("relations-blocks").locator(r('[data-testid="relations-chip"][data-id="EDT-0004"]')),
      ).toBeVisible();
      // …and the OTHER TAB's board badge flips via SSE.
      await expect(boardCard.locator('[data-testid="blocked-indicator"]')).toBeVisible({
        timeout: 4000,
      });

      // Remove flows back the same way.
      await page.locator(r('[data-testid="relations-remove"][data-id="EDT-0004"]')).click();
      await expect(
        page.getByTestId("relations-blocks").locator('[data-testid="relations-chip"]'),
      ).toHaveCount(0);
      await expect(boardCard.locator('[data-testid="blocked-indicator"]')).toHaveCount(0, {
        timeout: 4000,
      });
    } finally {
      await context2.close();
    }
  });

  test("dirty guards: tab switch and route leave confirm; dismiss keeps the editor", async ({ page }) => {
    await page.goto(r(`${base}/EDT/t/EDT-0001`));
    // D4 (TCK-0035): read by default — open an explicit edit session.
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await expect(source).toBeVisible();
    await source.fill("unsaved on purpose\n");

    // Dismiss the tab-switch confirm → the desc tab stays.
    page.once("dialog", (dialog) => dialog.dismiss());
    await page.getByTestId("tab-spec").click();
    await expect(page.getByTestId("editor-source")).toHaveAttribute("data-tab", "desc");

    // Accept → the switch happens (the desc draft is kept per tab).
    page.once("dialog", (dialog) => dialog.accept());
    await page.getByTestId("tab-spec").click();
    await expect(page.getByTestId("editor-source")).toHaveAttribute("data-tab", "spec");

    // The spec pane is clean; going back to desc restores the draft.
    await expect(page.getByTestId("editor-save")).toBeDisabled();
    await page.getByTestId("tab-desc").click();
    await expect(source).toHaveValue("unsaved on purpose\n");

    // Route leave guard: dismiss keeps the editor; accept navigates.
    page.once("dialog", (dialog) => dialog.dismiss());
    await page.getByTestId("nav-board").click();
    await expect(page.getByTestId("detail")).toBeVisible();
    page.once("dialog", (dialog) => dialog.accept());
    await page.getByTestId("nav-board").click();
    await expect(page.getByTestId("board")).toBeVisible();
  });

  // TCK-0048: the `?` sheet's "esc (detail) — back to the board". The same
  // dirty leave guard as the nav buttons, and open floating surfaces keep
  // the Escape for themselves.
  test("esc (detail) routes back to the board; the dirty guard applies (TCK-0048)", async ({ page }) => {
    await page.goto(r(`${base}/EDT/t/EDT-0001`));
    await expect(page.getByTestId("detail")).toBeVisible();

    // Clean Escape → straight back to the board (no confirm).
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("board")).toBeVisible();

    // Dirty Escape: dismissed confirm keeps the editor…
    await page.goto(r(`${base}/EDT/t/EDT-0001`));
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await expect(source).toBeVisible();
    await source.fill("unsaved on purpose\n");
    // Focus off the textarea (TCK-0077 made the title a rename button,
    // so it is no longer an inert blur target) — Esc with focus outside
    // a typing target is what routes home.
    await source.blur();
    page.once("dialog", (dialog) => dialog.dismiss());
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("detail")).toBeVisible();
    // …accepted confirm navigates (the draft stays as a crash guard).
    page.once("dialog", (dialog) => dialog.accept());
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("board")).toBeVisible();
  });

  test("esc with the relations picker open stays on the detail (TCK-0048)", async ({ page }) => {
    await page.goto(r(`${base}/EDT/t/EDT-0003`));
    await expect(page.getByTestId("detail")).toBeVisible();
    await page.getByTestId("relations-add").click();
    await expect(page.getByTestId("relations-picker")).toBeVisible();
    // Focus sits on the add button, not the picker's search field, so the
    // picker's own Escape handler never fires — Detail must defer anyway.
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("relations-picker")).toBeVisible();
    await expect(page.getByTestId("detail")).toBeVisible();
  });

  // TCK-0043: dark-mode readability is a base-layer contract. Form
  // controls don't inherit `color` by UA default, so a rule that only
  // sets a background reads as black-on-dark; the fix makes the edit
  // footer read with the page's theme colors. Computed-style proof in a
  // real browser (the vitest side pins the tokens.css text instead).
  test("dark mode: edit footer reads with the theme, not the UA black (TCK-0043)", async ({ page }) => {
    // Theme choice persists in localStorage — set dark BEFORE the app boots.
    await page.addInitScript(() => localStorage.setItem("ticket.spa.theme", "dark"));
    await page.goto(r(`${base}/EDT/t/EDT-0004`));
    await page.getByTestId("editor-edit").click();
    await expect(page.getByTestId("editor-source")).toBeVisible();

    // TCK-0101: the footer's buttons are shared .tk-btn variants now —
    // the secondaries read in the theme's --tk-text (#e6ebf1) and the
    // primary Save in --tk-on-accent (#12161c); never the fixed UA black.
    const expected: Record<string, string> = {
      "editor-revert": "rgb(230, 235, 241)",
      "editor-save": "rgb(18, 22, 28)",
      "editor-done": "rgb(230, 235, 241)",
    };
    for (const [testId, want] of Object.entries(expected)) {
      const color = await page.getByTestId(testId).evaluate((el) => getComputedStyle(el).color);
      expect(color, testId).toBe(want);
    }

    // color-scheme rides the html element (UA internals follow the theme)…
    expect(await page.evaluate(() => getComputedStyle(document.documentElement).colorScheme)).toBe("dark");
    // …and the accent buttons invert their foreground in dark mode
    // (--tk-on-accent #12161c on the lightened accent, not white).
    const onAccent = await page.getByRole("button", { name: "+ New" }).evaluate(
      (el) => getComputedStyle(el).color,
    );
    expect(onAccent).toBe("rgb(18, 22, 28)");

    // Leave the clean session (no dialog: nothing is dirty).
    await page.getByTestId("editor-done").click();
    await expect(page.getByTestId("editor-read")).toBeVisible();
  });

  // TCK-0052: a bare `task new` ticket (empty desc) used to read as an
  // empty bordered box ("0 lines") with "0 open …" chips and a Questions
  // (0) tab. Now the pane invites — edit here or the CLI twin with the
  // real id — the zero-count chips don't render, and the tab softens.
  // Runs LAST in the serial flow: it is the only test that writes
  // EDT-0003's desc, so nothing above can observe the fixture change.
  test("fresh ticket: the empty pane invites, zero chips stay home, the tab softens (TCK-0052)", async ({
    page,
  }) => {
    await page.goto(r(`${base}/EDT/t/EDT-0003`));
    const empty = page.getByTestId("editor-empty");
    await expect(empty).toBeVisible();
    await expect(empty).toContainText("No description yet — what does done look like?");
    await expect(empty).toContainText(r("ticket task EDT-0003 desc set"));
    await expect(page.getByTestId("editor-lines")).toHaveCount(0);
    // TCK-0099: one Edit — the toolbar's; the invitation points at it.
    await expect(page.getByTestId("editor-empty-edit")).toHaveCount(0);
    await expect(page.getByTestId("editor-edit")).toHaveCount(1);
    await expect(empty).toContainText("Press e or Edit above to write it.");
    await expect(page.getByTestId("open-comments-count")).toHaveCount(0);
    await expect(page.getByTestId("open-questions-count")).toHaveCount(0);
    await expect(page.getByTestId("tab-questions")).toHaveText("Questions");

    // The toolbar's Edit opens the session; a save round-trips out of
    // it — the invitation gives way to the real (one-line) document.
    await page.getByTestId("editor-edit").click();
    const source = page.getByTestId("editor-source");
    await expect(source).toBeVisible();
    await source.fill("born from the invitation\n");
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("editor-read")).toBeVisible();
    await expect(page.getByTestId("editor-empty")).toHaveCount(0);
    await expect(page.getByTestId("editor-lines")).toHaveCount(0); // TCK-0099: no lines counter
    expect((await descGet(r("EDT-0003"))).content).toBe("born from the invitation\n");
  });

  // TCK-0076: the detail id line IS the copy affordance — one click (or
  // Enter, it is a real button) puts the `<ID> — <title>` agent-prompt
  // header on the clipboard; the toast names the bytes either way (the
  // headless clipboard is often permission-denied, so the assertion is
  // the payload's presence in the toast — success ("copied …") and the
  // fallback carry the same bytes; the exact success text is the unit
  // test's job).
  test("clicking the id line copies `<ID> — <title>` and says so (TCK-0076)", async ({
    page,
  }) => {
    await page.goto(r(`${base}/EDT/t/EDT-0004`));
    const copyId = page.getByTestId("copy-id");
    await expect(copyId).toBeVisible();
    await expect(copyId).toHaveText(r("EDT-0004"));
    await copyId.click();
    await expect(page.getByTestId("editor-toast").first()).toContainText(
      r("EDT-0004 — Link target"),
    );
    // Keyboard parity: the affordance is a real button (focus + Enter).
    await copyId.focus();
    await copyId.press("Enter");
    await expect(page.getByTestId("editor-toast").last()).toContainText(
      r("EDT-0004 — Link target"),
    );
  });

  // TCK-0077: the detail title is editable — pencil (or clicking the
  // title) opens the composer-contract editor (focused, prefilled;
  // Enter saves, Escape cancels, blur saves). Runs LAST: it renames
  // EDT-0004, which nothing after it depends on.
  test("rename from the detail page: PATCH lands, board card follows, Escape never writes (TCK-0077)", async ({
    page,
    request,
  }) => {
    const title = () =>
      request
        .get(r(`${base}/api/projects/EDT/tasks/EDT-0004`))
        .then((response) => response.json() as Promise<{ data: { ticket: { title: string } } }>)
        .then((body) => body.data.ticket.title);
    expect(await title()).toBe("Link target");

    await page.goto(r(`${base}/EDT/t/EDT-0004`));
    await expect(page.getByTestId("detail-title")).toContainText("Link target");

    // Pencil → focused, prefilled editor; Enter saves.
    await page.getByTestId("title-edit").click();
    const input = page.getByTestId("title-input");
    await expect(input).toBeFocused();
    await expect(input).toHaveValue("Link target");
    await input.fill("Renamed link target");
    await input.press("Enter");
    await expect(input).toHaveCount(0);
    await expect(page.getByTestId("detail-title")).toContainText("Renamed link target");
    await expect(page.getByTestId("editor-toast").first()).toHaveText(r("renamed EDT-0004"));
    expect(await title()).toBe("Renamed link target"); // server truth

    // The board card carries the new title (fresh fetch of the refetched
    // list — the SSE leg is the unit suite's ProjectFeed contract).
    await page.goto(`${base}/EDT`);
    await expect(page.locator(r('[data-id="EDT-0004"]'))).toContainText("Renamed link target");

    // Escape cancels with zero writes.
    await page.goto(r(`${base}/EDT/t/EDT-0004`));
    await page.getByTestId("title-edit").click();
    await input.fill("Ghost rename");
    await input.press("Escape");
    await expect(input).toHaveCount(0);
    await expect(page.getByTestId("detail-title")).toContainText("Renamed link target");
    expect(await title()).toBe("Renamed link target"); // unchanged

    // Empty title: the server's validation toasts and the editor stays.
    await page.getByTestId("title-edit").click();
    await input.fill("");
    await input.press("Enter");
    await expect(input).toBeVisible(); // stays for input
    await expect(page.getByTestId("editor-toast").first()).toBeVisible();
    await input.press("Escape");
    await expect(input).toHaveCount(0);
  });

  test("TCK-0099: breadcrumb, sticky toolbar + sidebar on a long spec, `e` edits, the source soft-wraps", async ({
    page,
  }) => {
    const id = cli(["task", "new", "Long spec host", "--status", "doing"]).trim().split("\n")[0]!.trim();
    const spec = ["# Long spec", ...Array.from({ length: 60 }, (_, i) => `\nParagraph ${i} of a spec long enough to scroll well past the fold.`)].join("\n");
    cli(["task", id, "spec", "set"], { input: `${spec}\n` });
    cli(["task", id, "desc", "set"], {
      input: `A deliberately long description line that must soft-wrap inside the source editor instead of running off its right edge — ${"wrap ".repeat(40)}\n`,
    });
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(`${base}/EDT/t/${id}`);

    // The breadcrumb + the active Board nav.
    await expect(page.getByTestId("breadcrumb")).toHaveText(new RegExp(`EDT\\s*/\\s*doing\\s*/\\s*${id}`));
    await expect(page.getByTestId("nav-board")).toHaveClass(/active/);
    await expect(page.getByTestId("nav-board")).toHaveAttribute("aria-current", "page");

    // The long spec: the toolbar sits ABOVE the document and stays pinned
    // to the viewport top while the page scrolls; so does the sidebar.
    await page.getByTestId("tab-spec").click();
    const toolbar = page.getByTestId("doc-toolbar");
    const read = page.getByTestId("editor-read");
    expect((await toolbar.boundingBox())!.y).toBeLessThan((await read.boundingBox())!.y);
    await page.mouse.wheel(0, 2400);
    await expect.poll(async () => page.evaluate(() => window.scrollY)).toBeGreaterThan(1000);
    const pinned = (await toolbar.boundingBox())!;
    expect(pinned.y).toBeGreaterThanOrEqual(-1);
    expect(pinned.y).toBeLessThan(4);
    await expect(page.getByTestId("editor-edit")).toBeInViewport();
    await expect(page.getByTestId("copy-brief")).toBeInViewport();
    expect((await page.getByTestId("detail-sidebar").boundingBox())!.y).toBeLessThan(4);
    await expect(page.getByTestId("editor-lines")).toHaveCount(0);

    // `e` opens the edit session on the ACTIVE document, caret in source.
    await page.keyboard.press("e");
    const source = page.getByTestId("editor-source");
    await expect(source).toBeVisible();
    await expect(source).toHaveAttribute("data-tab", "spec");
    await expect(source).toBeFocused();
    await expect(source).not.toHaveValue(/^e/); // the key never typed into it
    await expect(page.getByTestId("editor-save")).toBeVisible();
    await page.getByTestId("editor-done").click();

    // The description source soft-wraps: no horizontal overflow.
    await page.getByTestId("tab-desc").click();
    await page.getByTestId("editor-edit").click();
    await expect(source).toHaveCSS("white-space", "pre-wrap");
    const overflow = await source.evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow).toBeLessThanOrEqual(1);
    await page.getByTestId("editor-done").click();

    // The sync internals: a quiet "Details" disclosure, Check sync inside.
    await expect(page.getByTestId("sync-summary")).toHaveText("Details");
    await page.getByTestId("sync-summary").click();
    await expect(page.getByRole("button", { name: "Check sync" })).toBeVisible();

    // The breadcrumb's project segment is the board link.
    await page.getByTestId("crumb-project").click();
    await expect(page).toHaveURL(`${base}/EDT`);
  });
});
