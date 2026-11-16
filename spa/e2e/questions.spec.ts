// The Q&A panel e2e (TCK-0027) — on a SPAWNED `ticket serve` over a
// HERMETIC temp project (same shape as e2e/comments.spec.ts; never the
// dogfood repo). THE CONCEPT'S CENTERPIECE runs here as one test:
//
//  THE LOOP — CLI subprocess `question add` → the inbox shows it (SSE, no
//  reload) → the human approves a suggestion in the WEB → CLI
//  `question list --status answered` sees it → CLI `resolve` → the web
//  tab collapses it (SSE). Agents ask, humans answer, agents act.
//
// Supporting coverage: inbox aggregation across 3 tickets with mixed
// statuses + the nav "Q N" badge; the deep-link focus pulse; the
// single-choice switch (TCK-6cbv) incl. the same-suggestion re-approve guard
// surfaced from the REAL server (against a deliberately stale tab — the
// race the guard exists for); answer-overwrite confirm; the guarded
// force-resolve; and two-tab web↔web liveness.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { isTaskNew } from "./ids.ts";
import { settle, trackWrites, useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("Q&A panel (spawned server, hermetic temp project)", () => {
  /** The CLI in the SECOND registered project's directory (its cwd
   * resolves that project through the world's registry). Its question
   * is never learned: `q-000001` is the PRIMARY's first. */
  function cliSecond(args: string[], options: { input?: string } = {}): string {
    const input = options.input !== undefined ? { input: r(options.input) } : {};
    const out = cliRaw(ids.args(args), { ...options, ...input, cwd: join(p.world, "proj2") });
    if (isTaskNew(args)) ids.learnOutput(out);
    return out;
  }

  const p = useProject("QST", () => {
    // A SECOND registered project (the cold-load race's non-primary
    // world, Run 2 F2): its own ticket + open question, and nothing
    // else — the primary's data must never leak into its surfaces.
    const second = join(p.world, "proj2");
    mkdirSync(second, { recursive: true });
    cli(["init", "SCD", "--path", second]);
    cliSecond(["task", "new", "Second project host"]);
    cliSecond(
      ["task", r("SCD-0001"), "question", "add"],
      { input: '{"question":"Second project only?","suggestions":[{"text":"ours"}]}' },
    );

    cli(["task", "new", "Mirror regeneration", "--status", "doing"]); // QST-0001
    cli(["task", "new", "Search tuning", "--status", "todo"]); // QST-0002
    cli(["task", "new", "Docs pass", "--status", "todo"]); // QST-0003

    // QST-0001: open q-000001 (2 suggestions), answered q-000002 (1 of 2
    // approved via CLI), resolved q-000003 (answered then resolved).
    cli(
      ["task", r("QST-0001"), "question", "add"],
      {
        input: [
          '{"question":"Should the mirror regenerate on every write or debounce?","suggestions":[{"text":"Every write — simpler, always consistent"},{"text":"Debounced 500ms"}]}',
          '{"question":"Which token budget for the agent loop?","suggestions":[{"text":"10k"},{"text":"40k"}]}',
          '{"question":"Freeform settled earlier?"}',
        ].join("\n"),
      },
    );
    cli(["task", r("QST-0001"), "question", "approve", "q-000002", "--suggestion", "1"]);
    cli(["task", r("QST-0001"), "question", "answer", "q-000003", "--text", "went with a paragraph"]);
    cli(["task", r("QST-0001"), "question", "resolve", "q-000003"]);

    // QST-0002: open q-000004 (2 suggestions).
    cli(["task", r("QST-0002"), "question", "add"], {
      input: '{"question":"Stem or prefix matching?","suggestions":[{"text":"stem"},{"text":"prefix"}]}',
    });
  });
  const { cli, cliRaw, ids, r } = p;

  test("inbox aggregates 3 tickets with mixed statuses; badge counts open", async ({ page }) => {
    await page.goto(`${p.base}/QST/q`);
    const list = page.getByTestId("inbox-list");
    await expect(list).toBeVisible();

    // TCK-0035 Q1: segmented views. OPEN queue first (oldest-first);
    // answered sits one tab away; resolved stays hidden entirely.
    const rows = list.getByTestId("inbox-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toHaveAttribute("data-qid", r("q-000001"));
    await expect(rows.nth(0)).toHaveAttribute("data-status", "open");
    await expect(rows.nth(0)).toContainText(r("QST-0001"));
    await expect(rows.nth(0)).toContainText("Mirror regeneration");
    await expect(rows.nth(1)).toHaveAttribute("data-qid", r("q-000004"));
    await expect(rows.nth(1)).toContainText("Search tuning");
    // TCK-7v8m: every card starts collapsed — the question (a link to its
    // page) and the option titles; each row shows its ticket's status.
    await expect(rows.nth(0).getByTestId("inbox-question-link")).toContainText(
      "Should the mirror regenerate",
    );
    await expect(rows.nth(0).getByTestId("inbox-option")).toHaveCount(2);
    await expect(rows.nth(0).getByTestId("q-option-approve")).toHaveCount(0);
    await expect(rows.nth(0).getByTestId("inbox-ticket-status")).toHaveText("doing");
    await expect(rows.nth(1).getByTestId("inbox-ticket-status")).toHaveText("todo");
    await expect(rows.nth(0)).toHaveAttribute("data-focused", "true");
    await page.getByTestId("inbox-view-answered").click();
    await expect(list.getByTestId("inbox-row")).toHaveCount(1);
    await expect(list.getByTestId("inbox-row")).toHaveAttribute("data-qid", r("q-000002"));

    // The nav badge counts the OPEN rows only (q-000001 + q-000004) —
    // TCK-0100: just the number.
    await expect(page.getByTestId("nav-questions-badge")).toHaveText("2");
  });

  test("THE LOOP: CLI asks → inbox shows (SSE) → web approves → CLI sees answered → CLI resolves → web collapses (SSE)", async ({
    page,
  }) => {
    await page.goto(`${p.base}/QST/q`);
    await expect(page.getByTestId("inbox-list")).toBeVisible();
    await expect(page.getByTestId("nav-questions-badge")).toHaveText("2");

    // 1. The agent asks — a CLI subprocess against the same project.
    cli(["task", r("QST-0003"), "question", "add"], {
      input: '{"question":"Ship the docs pass on Friday?","suggestions":[{"text":"yes, ship it"},{"text":"no, wait"}]}',
    });

    // 2. The inbox shows it WITHOUT any reload (SSE → refetch), and the
    //    nav badge counts it.
    const row = page.getByTestId("inbox-row").filter({ hasText: "Ship the docs pass" });
    await expect(row).toBeVisible({ timeout: 8000 });
    await expect(row).toHaveAttribute("data-qid", r("q-000005"));
    await expect(page.getByTestId("nav-questions-badge")).toHaveText("3", { timeout: 8000 });

    // 3. The human follows the row into the ticket's Questions tab.
    await row.getByTestId("inbox-row-link").click();
    await expect(page.getByTestId("questions-tab")).toBeVisible();
    const card = page.locator(r('[data-testid="question-card"][data-qid="q-000005"]'));
    await expect(card).toHaveAttribute("data-focused", "true"); // the deep-link pulse
    await expect(card).toHaveClass(/focus-pulse/);

    // 4. Approve a suggestion in the web — one click on the row's own
    //    Approve (TCK-0099), the question flips to answered.
    await card.getByTestId("q-option-approve").first().click();
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 15_000 });
    await expect(page.getByTestId("nav-questions-badge")).toHaveText("2", { timeout: 15_000 });

    // 5. The agent reads the answer channel — the SAME database.
    const answeredList = cli(["task", r("QST-0003"), "question", "list", "--status", "answered"]);
    expect(answeredList).toContain(r("q-000005"));

    // 6. The agent resolves — the web tab collapses it live (SSE).
    cli(["task", r("QST-0003"), "question", "resolve", "q-000005"]);
    await expect(card).toHaveCount(0, { timeout: 15_000 });
    await expect(page.getByTestId("resolved-chip").filter({ hasText: r("q-000005") })).toBeVisible({
      timeout: 15_000,
    });
    // Resolved leaves BOTH views (open+answered only). The project still
    // has q-000001 + q-000004 OPEN; q-000002 waits under Answered; and
    // q-000005 appears in NEITHER list anymore.
    await page.goto(`${p.base}/QST/q`);
    const rows = page.getByTestId("inbox-row");
    await expect(rows).toHaveCount(2);
    const ids = [];
    for (let i = 0; i < (await rows.count()); i++) {
      ids.push(await rows.nth(i).getAttribute("data-qid"));
    }
    expect(ids).toEqual([r("q-000001"), r("q-000004")]);
    await page.getByTestId("inbox-view-answered").click();
    const answeredRows = page.getByTestId("inbox-row");
    await expect(answeredRows).toHaveCount(1);
    await expect(answeredRows.first()).toHaveAttribute("data-qid", r("q-000002"));
  });

  test("the tab groups by status: open expanded, answered collapsed + expandable, resolved chips", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/QST/t/QST-0001`));
    await page.getByTestId("tab-questions").click();
    const tab = page.getByTestId("questions-tab");
    await expect(tab).toBeVisible();

    const open = page.locator(r('[data-testid="question-card"][data-qid="q-000001"]'));
    await expect(open).toHaveAttribute("data-status", "open");
    await expect(open.getByTestId("q-question")).toBeVisible(); // expanded
    // TCK-0099: one Approve per row (TCK-0042's radios + submit are
    // gone); clicking the suggestion TEXT never commits (the mis-click
    // case the select-then-submit guarded).
    expect(await open.getByTestId("q-option-approve").count()).toBe(2);
    await expect(open.getByTestId("question-approve")).toHaveCount(0);
    const writes = trackWrites(page);
    await open.getByTestId("q-option").first().getByTestId("q-option-title").click();
    await settle(page);
    expect(writes()).toEqual([]);
    await expect(open).toHaveAttribute("data-status", "open");

    const answered = page.locator(r('[data-testid="question-card"][data-qid="q-000002"]'));
    await expect(answered).toHaveAttribute("data-status", "answered");
    await expect(answered.getByTestId("q-question")).toHaveCount(0); // collapsed
    await answered.getByTestId("question-expand").click();
    await expect(answered.getByTestId("q-question")).toBeVisible();
    await expect(answered.getByTestId("q-option-approved")).toHaveCount(1);
    await expect(
      answered.locator('[data-testid="q-option"][data-idx="0"]'),
    ).toContainText("10k");
    await expect(answered.getByTestId("question-answer")).toHaveCount(0); // approved, not answered
    await expect(answered.getByTestId("question-resolve")).toBeVisible();
    await expect(answered).toContainText("agent action — force close");

    await expect(page.getByTestId("resolved-chip").filter({ hasText: r("q-000003") })).toBeVisible();
  });

  test("re-approve guard surfaced from the real server; a DIFFERENT suggestion switches", async ({
    page,
  }) => {
    // Approve suggestion 1 server-side first (CLI), then hand the tab a
    // STALE open-list — the race the Invalid guard exists for. The Approve
    // click hits the REAL route and the guard's message surfaces inline.
    cli(["task", r("QST-0002"), "question", "approve", "q-000004", "--suggestion", "1"]);

    const staleRow = {
      id: r("q-000004"),
      date: "2026-08-24T09:00:00Z",
      status: "open",
      question: "Stem or prefix matching?",
      suggestions: [
        { text: "stem", approved: false },
        { text: "prefix", approved: false },
      ],
      answer: null,
    };
    const envelope = (rows: unknown[]) => ({
      ok: true,
      data: { rows, total: rows.length, shown: rows.length },
    });
    await page.route(r("**/api/projects/*/tasks/QST-0002/questions*"), async (route) => {
      const request = route.request();
      const url = new URL(request.url());
      if (request.method() === "GET" && url.searchParams.get("status") !== null) {
        const status = url.searchParams.get("status");
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: JSON.stringify(envelope(status === "open" ? [staleRow] : [])),
        });
        return;
      }
      await route.continue(); // the approve POSTs hit the REAL server
    });

    await page.goto(r(`${p.base}/QST/t/QST-0002?tab=questions`));
    const card = page.locator(r('[data-testid="question-card"][data-qid="q-000004"]'));
    expect(await card.getByTestId("q-option-approve").count()).toBe(2);

    // Same suggestion (one click, TCK-0099): the real server refuses; the
    // guard surfaces.
    await card.locator('[data-testid="q-option-approve"][data-idx="0"]').click();
    await expect(card.getByTestId("q-error")).toContainText("already approved", {
      timeout: 8000,
    });
    await expect(card.getByTestId("q-error")).toContainText("single choice");

    // A DIFFERENT suggestion switches (TCK-6cbv: single choice replaces).
    await card.locator('[data-testid="q-option-approve"][data-idx="1"]').click();
    await expect(card.getByTestId("q-error")).toHaveCount(0, { timeout: 8000 });
    const answered = cli(["task", r("QST-0002"), "question", "list", "--status", "answered"]);
    expect(answered).toContain(r("q-000004"));
    expect(answered).toContain("2 (1 approved)");
    await page.unroute(r("**/api/projects/*/tasks/QST-0002/questions*"));
  });

  test("answer composer: fresh answer needs no confirm; overwrite asks and obeys", async ({ page }) => {
    await page.goto(r(`${p.base}/QST/t/QST-0001?tab=questions`));
    const card = page.locator(r('[data-testid="question-card"][data-qid="q-000001"]'));
    await expect(card).toBeVisible();

    // Fresh answer: no dialog, lands immediately (and the card STAYS
    // expanded across the regroup so the blockquote is visible).
    let dialogs = 0;
    const counter = (dialog: import("@playwright/test").Dialog) => {
      dialogs += 1;
      void dialog.dismiss(); // a fresh answer must never even ask
    };
    page.on("dialog", counter);
    await card.getByTestId("q-answer-text").fill("Regenerate on every write.");
    await card.getByTestId("q-answer-send").click();
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 15_000 });
    await expect(card.getByTestId("question-answer")).toContainText("Regenerate on every write.");
    expect(dialogs).toBe(0);
    page.off("dialog", counter);
    await expect(card.getByTestId("q-answer-text")).toHaveValue("Regenerate on every write.");

    // Overwrite DECLINED: the dialog refuses, nothing changes.
    page.once("dialog", (dialog) => void dialog.dismiss());
    await card.getByTestId("q-answer-text").fill("Actually, debounce.");
    const declinedWrites = trackWrites(page);
    await card.getByTestId("q-answer-send").click();
    await settle(page);
    expect(declinedWrites()).toEqual([]);
    await expect(card.getByTestId("question-answer")).toContainText("Regenerate on every write.");

    // Overwrite ACCEPTED: the single slot is rewritten.
    page.once("dialog", (dialog) => void dialog.accept());
    await card.getByTestId("q-answer-send").click();
    await expect(card.getByTestId("question-answer")).toContainText("Actually, debounce.", {
      timeout: 8000,
    });
  });

  test("force-resolve is confirm-guarded; accepting collapses to a chip", async ({ page }) => {
    // q-000001 is answered (previous test); resolve it from the web.
    await page.goto(r(`${p.base}/QST/t/QST-0001?tab=questions`));
    const card = page.locator(r('[data-testid="question-card"][data-qid="q-000001"]'));
    await card.getByTestId("question-expand").click();
    await expect(card.getByTestId("question-resolve")).toBeVisible();

    page.once("dialog", (dialog) => void dialog.dismiss());
    const declinedWrites = trackWrites(page);
    await card.getByTestId("question-resolve").click();
    await settle(page);
    expect(declinedWrites()).toEqual([]);
    await expect(card).toHaveAttribute("data-status", "answered"); // declined: unchanged

    page.once("dialog", (dialog) => {
      expect(dialog.message()).toContain("agent action — force close");
      void dialog.accept();
    });
    await card.getByTestId("question-resolve").click();
    await expect(card).toHaveCount(0, { timeout: 15_000 });
    await expect(page.getByTestId("resolved-chip").filter({ hasText: r("q-000001") })).toBeVisible();

    // The CLI agrees it is resolved (and terminal).
    const resolvedList = cli(["task", r("QST-0001"), "question", "list", "--status", "resolved"]);
    expect(resolvedList).toContain(r("q-000001"));
  });

  test("two-tab liveness: an approve in one tab appears in the other (SSE)", async ({ page, browser }) => {
    const context2 = await browser.newContext();
    const page2 = await context2.newPage();
    try {
      await page.goto(r(`${p.base}/QST/t/QST-0001?tab=questions`));
      await page2.goto(r(`${p.base}/QST/t/QST-0001?tab=questions`));
      const card2 = page2.locator(r('[data-testid="question-card"][data-qid="q-000002"]'));
      await card2.getByTestId("question-expand").click();
      await expect(card2.getByTestId("q-question")).toBeVisible();
      expect(await card2.getByTestId("q-option-approve").count()).toBe(1);

      // q-000002 has suggestion 2 un-approved; approve it in tab 1 (one
      // click, TCK-0099)…
      const card = page.locator(r('[data-testid="question-card"][data-qid="q-000002"]'));
      await card.getByTestId("question-expand").click();
      await card.locator('[data-testid="q-option-approve"][data-idx="1"]').click();

      // …and tab 2 sees the approval SWITCH (single choice, TCK-6cbv)
      // without any reload.
      await expect(
        card2.locator('[data-testid="q-option"][data-idx="1"] [data-testid="q-option-approved"]'),
      ).toBeVisible({ timeout: 8000 });
      await expect(card2.getByTestId("q-option-approved")).toHaveCount(1);
      await expect(card2.locator('[data-testid="q-option-approve"][data-idx="0"]')).toBeVisible();
    } finally {
      await context2.close();
    }
  });

  test("deep link focus pulse lands on the question, expanded", async ({ page }) => {
    await page.goto(r(`${p.base}/QST/t/QST-0001?tab=questions&focus=q-000002`));
    const card = page.locator(r('[data-testid="question-card"][data-qid="q-000002"]'));
    await expect(page.getByTestId("questions-tab")).toBeVisible();
    await expect(card).toHaveAttribute("data-focused", "true");
    await expect(card).toHaveClass(/focus-pulse/);
    await expect(card.getByTestId("q-question")).toBeVisible(); // focus expands
    await expect(page.getByTestId("editor-source")).toHaveCount(0); // the tab switched
  });

  test("COLD LOAD of a secondary project: only its own rows, no foreign ids, no 404s", async ({
    page,
  }) => {
    // Run 2 F2: setup-time fetches used to fire before the project
    // context was published, so /SCD surfaces rendered the PRIMARY's
    // data — foreign rows whose detail links then 404'd. The request
    // layer derives the API path's project from the route at request
    // time (TCK-nmah: `/api/projects/<CODE>/…`, no server default); a full-page load of the SECONDARY project must see only
    // its own world.
    const failures: Array<{ url: string; status: number }> = [];
    page.on("response", (response) => {
      if (response.status() >= 400) {
        failures.push({ url: response.url(), status: response.status() });
      }
    });

    // The inbox, cold.
    await page.goto(`${p.base}/SCD/q`);
    const list = page.getByTestId("inbox-list");
    await expect(list).toBeVisible();
    const rows = list.getByTestId("inbox-row");
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText(r("SCD-0001"));
    await expect(rows.first()).toContainText("Second project host");
    await expect(list).not.toContainText("QST-");
    await expect(page.getByTestId("nav-questions-badge")).toHaveText("1");

    // The board, cold: its own ticket, no primary cards, no 404s (the
    // old failure mode surfaced as per-card `task show` 404s for the
    // primary's ticket ids).
    await page.goto(`${p.base}/SCD`);
    const card = page.getByTestId("ticket-card").filter({ hasText: "Second project host" });
    await expect(card).toBeVisible();
    await expect(page.getByTestId("board")).not.toContainText("QST-");
    expect(failures, "no request may fail on a secondary project's cold load").toEqual([]);
  });

  test("a soft-deleted ticket's inbox row carries the deleted chip", async ({ page }) => {
    // Run 2 F3: soft-deleted tickets' questions stay listed (parity
    // with the ticket-scoped list) and their rows are now marked.
    cli(["task", "new", "Doomed host"]); // QST-0004
    cli(["task", r("QST-0004"), "question", "add"], {
      input: '{"question":"delete the host?","suggestions":[]}',
    });
    cli(["task", r("QST-0004"), "delete"]);
    await page.goto(`${p.base}/QST/q`);
    const row = page.locator(r('[data-testid="inbox-row"][data-qid="q-000006"]'));
    await expect(row).toBeVisible();
    await expect(row).toContainText("Doomed host");
    const chip = row.getByTestId("inbox-deleted-chip");
    await expect(chip).toBeVisible();
    await expect(chip).toHaveText("deleted");
    // Exactly one chip in the whole inbox — every other host is live.
    await expect(page.getByTestId("inbox-deleted-chip")).toHaveCount(1);
  });

  test("TCK-0100: inbox one-click approve per suggestion; a click on the TEXT never commits", async ({ page }) => {
    cli(["task", r("QST-0003"), "question", "add"], {
      input: '{"question":"Inbox mis-click safety with `code`?","suggestions":[{"text":"safe `a`"},{"text":"safe b"}]}',
    });
    await page.goto(`${p.base}/QST/q`);
    const row = page.locator('[data-testid="inbox-row"]').filter({ hasText: "Inbox mis-click safety" });
    await expect(row).toBeVisible();
    // Collapsed on arrival (TCK-7v8m); markdown renders inline (no backticks).
    await expect(row.getByTestId("inbox-question-link").locator("code")).toHaveText("code");
    await expect(row.getByTestId("inbox-option").first().locator("code")).toHaveText("a");
    await row.getByRole("button", { name: "toggle question" }).click();
    await expect(row.getByTestId("q-option")).toHaveCount(2);
    await expect(row.getByTestId("q-option").first().locator("code")).toHaveText("a");

    // A click on the option text alone must NOT commit.
    const writes = trackWrites(page);
    await row.locator('[data-testid="q-option"][data-idx="1"]').getByTestId("q-option-title").click();
    await settle(page);
    expect(writes()).toEqual([]);
    const stillOpen = cli(["task", r("QST-0003"), "question", "list", "--status", "open"]);
    expect(stillOpen).toContain("Inbox mis-click safety");

    // The row's own Approve commits exactly that suggestion (the second).
    await row.locator('[data-testid="q-option-approve"][data-idx="1"]').click();
    await expect(row).toHaveCount(0, { timeout: 15_000 });
    await page.getByTestId("inbox-view-answered").click();
    const answeredRow = page
      .locator('[data-testid="inbox-row"]')
      .filter({ hasText: "Inbox mis-click safety" });
    await expect(answeredRow).toHaveAttribute("data-status", "answered");
    const answered = cli(["task", r("QST-0003"), "question", "list", "--status", "answered"]);
    expect(answered).toContain("Inbox mis-click safety");
    expect(answered).toContain("2 (1 approved)");
  });

  test("TCK-0100: inbox keyboard — j/k move, a digit picks (no commit), Enter approves, o opens", async ({ page }) => {
    cli(["task", r("QST-0002"), "question", "add"], {
      input: [
        '{"question":"Keyboard first?","suggestions":[{"text":"kb one"},{"text":"kb two"}]}',
        '{"question":"Keyboard second?","suggestions":[{"text":"kb three"}]}',
      ].join("\n"),
    });
    await page.goto(`${p.base}/QST/q`);
    const rows = page.getByTestId("inbox-row");
    await expect(rows.first()).toHaveAttribute("data-focused", "true");
    const first = rows.filter({ hasText: "Keyboard first?" });
    const second = rows.filter({ hasText: "Keyboard second?" });
    await expect(first).toBeVisible();
    // Walk down to "Keyboard first?" with j.
    for (let i = 0; i < 10 && (await first.getAttribute("data-focused")) !== "true"; i++) {
      await page.keyboard.press("j");
    }
    await expect(first).toHaveAttribute("data-focused", "true");

    // A digit only PICKS: visible, nothing sent.
    const writes = trackWrites(page);
    await page.keyboard.press("2");
    await expect(first.locator('[data-testid="q-option"][data-idx="1"]')).toHaveAttribute("data-picked", "true");
    await settle(page);
    expect(writes()).toEqual([]);
    expect(cli(["task", r("QST-0002"), "question", "list", "--status", "open"])).toContain("Keyboard first?");

    // Enter approves the pick; the focus hands over to the next question.
    await page.keyboard.press("Enter");
    await expect(first).toHaveCount(0, { timeout: 15_000 });
    expect(cli(["task", r("QST-0002"), "question", "list", "--status", "answered"])).toContain("Keyboard first?");
    await expect(second).toHaveAttribute("data-focused", "true");

    // o opens the focused question's ticket (the deep-link focus pulse).
    await page.keyboard.press("o");
    await expect(page.getByTestId("questions-tab")).toBeVisible();
    expect(page.url()).toContain(r("/QST/t/QST-0002?tab=questions&focus="));

    // TCK-7v8m: Enter with no pick opens the focused question's page.
    await page.goto(`${p.base}/QST/q`);
    await expect(rows.first()).toHaveAttribute("data-focused", "true");
    const focusedQid = await rows.first().getAttribute("data-qid");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", focusedQid!);
    expect(new URL(page.url()).pathname).toBe(`/QST/q/${focusedQid}`);

    // The shortcut sheet documents the inbox keys.
    await page.keyboard.press("?");
    await expect(page.getByTestId("shortcut-help")).toContainText("Pick that suggestion of the focused question");
  });

  test("TCK-0099: the detail panel renders inline markdown in questions; one-click approve per row", async ({
    page,
  }) => {
    cli(["task", r("QST-0003"), "question", "add"], {
      input:
        '{"question":"Should the `open` status count as **active** work?","suggestions":[{"text":"Yes — `open` covers todo and doing"},{"text":"No, only `doing`"}]}',
    });
    await page.goto(r(`${p.base}/QST/t/QST-0003?tab=questions`));
    const card = page.locator('[data-testid="question-card"]').filter({ hasText: "count as" });
    await expect(card).toHaveAttribute("data-status", "open");
    const text = card.getByTestId("q-question");
    await expect(text.locator("code")).toHaveText("open");
    await expect(text.locator("strong")).toHaveText("active");
    await expect(text).not.toContainText("`");
    await expect(card.getByTestId("q-option").first().locator("code")).toHaveText("open");
    // No "Questions · <id>" heading (the tab names the panel).
    await expect(page.getByTestId("questions-tab")).not.toContainText("Questions ·");

    // One click on the second row's Approve commits exactly that row.
    await card.locator('[data-testid="q-option-approve"][data-idx="1"]').click();
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 15_000 });
    await expect(card.locator('[data-testid="q-option"][data-idx="1"] [data-testid="q-option-approved"]')).toBeVisible();
    const answered = cli(["task", r("QST-0003"), "question", "list", "--status", "answered"]);
    expect(answered).toContain("count as");
  });

  test("TCK-0106: reopen changes a decision of record — web reopen, CLI re-answer + resolve, CLI reopen (SSE)", async ({
    page,
  }) => {
    // q-000003 on QST-0001 was answered then resolved in setup.
    await page.goto(r(`${p.base}/QST/t/QST-0001?tab=questions`));
    const card = page.locator(r('[data-testid="question-card"][data-qid="q-000003"]'));
    const reopen = page.locator(r('[data-testid="question-reopen"][data-qid="q-000003"]'));
    await expect(reopen).toBeVisible();

    page.once("dialog", (dialog) => void dialog.dismiss());
    const declinedWrites = trackWrites(page);
    await reopen.click();
    await settle(page);
    expect(declinedWrites()).toEqual([]);
    await expect(card).toHaveCount(0); // declined: still a chip

    page.once("dialog", (dialog) => {
      expect(dialog.message()).toContain("change its decision");
      void dialog.accept();
    });
    await reopen.click();
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 15_000 });
    await expect(card.getByTestId("question-revised")).toBeVisible();
    await expect(card.getByTestId("question-answer")).toContainText("went with a paragraph");
    const json = JSON.parse(cli(["task", r("QST-0001"), "question", "list", "--status", "answered", "--json"]));
    const row = json.data.rows.find((row: { id: string }) => row.id === r("q-000003"));
    expect(row.revised).toMatch(/^\d{4}-\d{2}-\d{2}T/);

    // The agent records the new decision and resolves again; the web follows (SSE).
    cli(["task", r("QST-0001"), "question", "answer", "q-000003", "--text", "skip it after all"]);
    cli(["task", r("QST-0001"), "question", "resolve", "q-000003"]);
    await expect(card).toHaveCount(0, { timeout: 15_000 });
    await expect(page.getByTestId("resolved-chip").filter({ hasText: r("q-000003") })).toBeVisible();

    // A CLI reopen surfaces live too (the watcher's `reopened` synthetic).
    const reopened = cli(["task", r("QST-0001"), "question", "reopen", "q-000003"]);
    expect(reopened.startsWith(`## ${r("q-000003")} · answered · revised `)).toBe(true);
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 15_000 });
    await expect(card.getByTestId("question-answer")).toContainText("skip it after all");
  });

  // --- TCK-6cbv: changing a decision before resolve, and the clarify flag ----------

  /** A fresh host ticket with one question; returns [ticket, qid]. */
  function hostWithQuestion(title: string, question: string): [string, string] {
    const ticket = cli(["task", "new", title]).split("\n")[0]!.trim();
    const out = cli(["task", ticket, "question", "add"], { input: question, json: true });
    const qid = JSON.parse(out).data.rows[0].id as string;
    return [ticket, qid];
  }

  test("TCK-6cbv: single choice — another Approve switches, Undo withdraws, Clear empties the answer", async ({
    page,
  }) => {
    const [ticket, qid] = hostWithQuestion(
      "Switch host",
      '{"question":"Which cache?","suggestions":[{"text":"lru"},{"text":"lfu"}]}',
    );
    await page.goto(`${p.base}/QST/t/${ticket}?tab=questions`);
    const card = page.locator(`[data-testid="question-card"][data-qid="${qid}"]`);
    await card.locator('[data-testid="q-option-approve"][data-idx="0"]').click();
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 8000 });
    await card.locator('[data-testid="q-option-approve"][data-idx="1"]').click();
    await expect(
      card.locator('[data-testid="q-option"][data-idx="1"] [data-testid="q-option-approved"]'),
    ).toBeVisible({ timeout: 8000 });
    await expect(card.getByTestId("q-option-approved")).toHaveCount(1);
    expect(cli(["task", ticket, "question", "list", "--status", "answered"])).toContain("2 (1 approved)");

    await card.locator('[data-testid="q-option-undo"][data-idx="1"]').click();
    await expect(card).toHaveAttribute("data-status", "open", { timeout: 8000 });
    await expect(card.getByTestId("q-option-approved")).toHaveCount(0);

    // A free answer (CLI) can be cleared from the web: open again.
    cli(["task", ticket, "question", "answer", qid, "--text", "neither, for now"]);
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 15_000 });
    // The card stays expanded (the Undo above expanded it).
    await card.getByTestId("question-answer-clear").click();
    await expect(card).toHaveAttribute("data-status", "open", { timeout: 8000 });
    await expect(card.getByTestId("question-answer")).toHaveCount(0);
  });

  test("TCK-6cbv: multiple choice — each option toggles under the pick-any hint", async ({ page }) => {
    const [ticket, qid] = hostWithQuestion(
      "Toggle host",
      '{"question":"Which regions?","suggestions":[{"text":"eu"},{"text":"us"},{"text":"ap"}],"multiple":true}',
    );
    await page.goto(`${p.base}/QST/t/${ticket}?tab=questions`);
    const card = page.locator(`[data-testid="question-card"][data-qid="${qid}"]`);
    await expect(card.getByTestId("q-multiple")).toHaveText("Multiple choice — pick any");
    await card.locator('[data-testid="q-option-approve"][data-idx="0"]').click();
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 8000 });
    await card.locator('[data-testid="q-option-approve"][data-idx="2"]').click();
    await expect(card.getByTestId("q-option-approved")).toHaveCount(2, { timeout: 8000 });
    await card.locator('[data-testid="q-option-undo"][data-idx="0"]').click();
    await expect(card.getByTestId("q-option-approved")).toHaveCount(1, { timeout: 8000 });
    await expect(
      card.locator('[data-testid="q-option"][data-idx="2"] [data-testid="q-option-approved"]'),
    ).toBeVisible();
  });

  test("TCK-6cbv: Need more context from the inbox — waiting on agent until the agent edits (SSE)", async ({
    page,
  }) => {
    const [ticket, qid] = hostWithQuestion(
      "Clarify host",
      '{"question":"Ship the beta?","suggestions":[{"text":"yes"},{"text":"no"}]}',
    );
    await page.goto(`${p.base}/QST/q`);
    const row = page.locator(`[data-testid="inbox-row"][data-qid="${qid}"]`);
    await expect(row).toBeVisible({ timeout: 8000 });
    await row.getByRole("button", { name: "toggle question" }).click();
    // TCK-7v8m: the free-answer textarea doubles as the clarify note.
    await row.getByTestId("q-answer-text").fill("Which beta — web or CLI?");
    await row.getByTestId("q-clarify").click();
    await expect(row.getByTestId("inbox-waiting-marker")).toBeVisible({ timeout: 8000 });
    await expect(row.getByTestId("q-clarify-note")).toContainText("Which beta — web or CLI?");
    expect(cli(["task", ticket, "question", "list"])).toContain("**clarify** · Ship the beta?");
    expect(cli(["task", ticket])).toContain(`${qid} clarify`);

    // The agent answers by editing; the marker leaves live.
    cli(["task", ticket, "question", "edit", qid], {
      input: '{"question":"Ship the web beta on Friday?","suggestions":[{"text":"yes"},{"text":"no"}]}',
    });
    await expect(row.getByTestId("inbox-waiting-marker")).toHaveCount(0, { timeout: 15_000 });
    await expect(row.getByTestId("q-question")).toContainText("Ship the web beta on Friday?");
  });

  test("TCK-y72z: answered cards show their outcome and its date without expanding", async ({ page }) => {
    const [freeTicket, freeQid] = hostWithQuestion(
      "Outcome free host",
      '{"question":"Whose phone may sign in?","suggestions":[{"text":"Any phone"},{"text":"A paired phone"},{"text":"No phones"}]}',
    );
    cli(["task", freeTicket, "question", "answer", freeQid, "--text", "Only the owner's own phone for now."]);
    const [pickTicket, pickQid] = hostWithQuestion(
      "Outcome pick host",
      '{"question":"Which store backs sessions?","suggestions":[{"text":"memory"},{"text":"sqlite"}]}',
    );
    cli(["task", pickTicket, "question", "approve", pickQid, "--suggestion", "2"]);
    // The CLI JSON view carries the derived date.
    const listed = JSON.parse(cli(["task", pickTicket, "question", "list", "--status", "answered"], { json: true }));
    expect(typeof listed.data.rows[0].decided).toBe("string");

    await page.goto(`${p.base}/QST/q`);
    await page.getByTestId("inbox-view-answered").click();
    const free = page.locator(`[data-testid="inbox-row"][data-qid="${freeQid}"]`);
    const pick = page.locator(`[data-testid="inbox-row"][data-qid="${pickQid}"]`);
    await expect(free.getByTestId("q-outcome")).toBeVisible({ timeout: 8000 });
    await expect(free.getByTestId("question-decision")).toHaveCount(0); // still collapsed
    await expect(free.getByTestId("q-outcome-answer")).toHaveText("“Only the owner's own phone for now.”");
    await expect(free.getByTestId("q-outcome-meta")).toContainText("answered just now");
    await expect(pick.getByTestId("q-outcome-option")).toHaveText(/✓\s*Option 2 ·\s+sqlite/);
    await expect(pick.getByTestId("q-outcome-meta")).toContainText("answered just now");
    await expect(pick.getByTestId("inbox-age")).toHaveText("just now");
  });
});
