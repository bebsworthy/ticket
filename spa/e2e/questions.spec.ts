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
// race the guard exists for); the own-words answer and its undo; the
// guarded force-resolve; and two-tab web↔web liveness. TCK-paa6: every
// decision goes through the decision panel (a card, then Decide).

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { isTaskNew } from "./ids.ts";
import { nextFrames, settle, trackWrites, useProject } from "./fixture.ts";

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

  /** Choose option `idx` (0-based) on a card's decision panel, then Decide. */
  async function decide(scope: import("@playwright/test").Locator, idx: number): Promise<void> {
    await scope.locator(`[data-testid="q-option"][data-idx="${idx}"]`).click();
    await scope.getByTestId("q-decide").click();
  }

  test("inbox aggregates 3 tickets with mixed statuses; badge counts To decide", async ({ page }) => {
    await page.goto(`${p.base}/QST/q`);
    const list = page.getByTestId("inbox-list");
    await expect(list).toBeVisible();

    // TCK-t8a2: To decide first, grouped by ticket; Waiting on agent one
    // tab away; resolved stays hidden entirely.
    const rows = list.getByTestId("inbox-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toHaveAttribute("data-qid", r("q-000001"));
    await expect(rows.nth(0)).toHaveAttribute("data-status", "open");
    await expect(rows.nth(1)).toHaveAttribute("data-qid", r("q-000004"));
    const groups = list.getByTestId("inbox-group");
    await expect(groups).toHaveCount(2);
    await expect(groups.nth(0)).toContainText(r("QST-0001"));
    await expect(groups.nth(0)).toContainText("Mirror regeneration");
    await expect(groups.nth(1)).toContainText("Search tuning");
    await expect(groups.nth(0).getByTestId("inbox-group-link")).toHaveAttribute(
      "aria-label",
      r("Open ticket QST-0001: Mirror regeneration"),
    );
    // No inline expansion: one panel beside the list, on the first row.
    await expect(rows.nth(0)).toHaveAttribute("aria-current", "true");
    await expect(rows.nth(0)).toContainText("Should the mirror regenerate");
    await expect(page.getByTestId("decision-panel")).toHaveCount(1);
    await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", r("q-000001"));
    await expect(page.getByTestId("inbox-tab-decide")).toHaveText(/To decide\s+2/);
    await expect(page.getByTestId("inbox-tab-waiting")).toHaveText(/Waiting on agent\s+1/);
    await page.getByTestId("inbox-tab-waiting").click();
    await expect(list.getByTestId("inbox-row")).toHaveCount(1);
    await expect(list.getByTestId("inbox-row")).toHaveAttribute("data-qid", r("q-000002"));

    // The nav badge is the To decide count (q-000001 + q-000004) —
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

    // 3. The human selects the row, peeks at the ticket in the drawer
    //    (TCK-srfk), then follows it to the full page's Questions tab.
    await row.click();
    await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", r("q-000005"));
    await page.getByTestId("q-open-ticket").click();
    await expect(page.getByTestId("peek-from")).toContainText(r("opened from q-000005"));
    await page.getByTestId("peek-full").click();
    await expect(page).toHaveURL(new RegExp(`/QST/t/${r("QST-0003")}$`));
    await page.getByTestId("tab-questions").click();
    await expect(page.getByTestId("questions-tab")).toBeVisible();
    const card = page.locator(r('[data-testid="question-card"][data-qid="q-000005"]'));

    // 4. Decide in the web — a card, then Decide (TCK-paa6); the
    //    question flips to answered.
    await decide(card, 0);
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
    await page.getByTestId("inbox-tab-waiting").click();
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
    // TCK-paa6: option cards, nothing chosen; a click only chooses (the
    // mis-click case), Decide commits.
    await expect(open.getByTestId("q-option")).toHaveCount(2);
    await expect(open.locator('[data-testid="q-option"][aria-checked="true"]')).toHaveCount(0);
    await expect(open.getByTestId("q-decide")).toBeDisabled();
    const writes = trackWrites(page);
    await open.getByTestId("q-option").first().getByTestId("q-option-title").click();
    await expect(open.getByTestId("q-option").first()).toHaveAttribute("aria-checked", "true");
    await settle(page);
    expect(writes()).toEqual([]);
    await expect(open).toHaveAttribute("data-status", "open");
    await expect(open.locator(".qstatus")).toHaveText("open"); // one lowercase vocabulary

    const answered = page.locator(r('[data-testid="question-card"][data-qid="q-000002"]'));
    await expect(answered).toHaveAttribute("data-status", "answered");
    await expect(answered.getByTestId("q-question")).toHaveCount(0); // collapsed
    await answered.getByTestId("question-expand").click();
    await expect(answered.getByTestId("q-question")).toBeVisible();
    await expect(answered.getByTestId("q-decided-choice")).toHaveText("10k");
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
    await expect(card.getByTestId("q-option")).toHaveCount(2);

    // Same suggestion: the real server refuses; the guard surfaces.
    await decide(card, 0);
    await expect(card.getByTestId("q-error")).toContainText("already approved", {
      timeout: 8000,
    });
    await expect(card.getByTestId("q-error")).toContainText("single choice");

    // A DIFFERENT suggestion switches (TCK-6cbv: single choice replaces).
    await decide(card, 1);
    await expect(card.getByTestId("q-error")).toHaveCount(0, { timeout: 8000 });
    const answered = cli(["task", r("QST-0002"), "question", "list", "--status", "answered"]);
    expect(answered).toContain(r("q-000004"));
    expect(answered).toContain("2 (1 approved)");
    await page.unroute(r("**/api/projects/*/tasks/QST-0002/questions*"));
  });

  test("own words: the box opens on demand, sends without a dialog, and Undo restores the open question", async ({ page }) => {
    await page.goto(r(`${p.base}/QST/t/QST-0001?tab=questions`));
    const card = page.locator(r('[data-testid="question-card"][data-qid="q-000001"]'));
    await expect(card).toBeVisible();
    await expect(card.getByTestId("q-box-text")).toHaveCount(0); // closed until asked for

    let dialogs = 0;
    const counter = (dialog: import("@playwright/test").Dialog) => {
      dialogs += 1;
      void dialog.dismiss();
    };
    page.on("dialog", counter);
    await card.getByTestId("q-answer-open").click();
    await card.getByTestId("q-box-text").fill("Regenerate on every write.");
    await card.getByTestId("q-box-send").click();
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 15_000 });
    await expect(card.getByTestId("question-answer")).toContainText("Regenerate on every write.");
    await expect(card.getByTestId("q-status-decided")).toContainText("Answered in your words");
    expect(dialogs).toBe(0);
    page.off("dialog", counter);

    // Change → own words again overwrites the single slot.
    await card.getByTestId("q-change").click();
    await card.getByTestId("q-answer-open").click();
    await card.getByTestId("q-box-text").fill("Actually, debounce.");
    await card.getByTestId("q-box-send").click();
    await expect(card.getByTestId("question-answer")).toContainText("Actually, debounce.", { timeout: 8000 });
    expect(cli(["task", r("QST-0001"), "question", "list", "--status", "answered"])).toContain(r("q-000001"));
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
      await expect(card2.getByTestId("q-decided-choice")).toHaveText("10k");

      // q-000002 has option 1 approved; Change it to option 2 in tab 1…
      const card = page.locator(r('[data-testid="question-card"][data-qid="q-000002"]'));
      await card.getByTestId("question-expand").click();
      await card.getByTestId("q-change").click();
      await expect(card.locator('[data-testid="q-option"][data-idx="0"]')).toHaveAttribute("aria-checked", "true");
      await decide(card, 1);

      // …and tab 2 sees the approval SWITCH (single choice, TCK-6cbv)
      // without any reload.
      await expect(card2.getByTestId("q-decided-choice")).toHaveText("40k", { timeout: 8000 });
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
    await expect(list.getByTestId("inbox-group")).toContainText(r("SCD-0001"));
    await expect(list.getByTestId("inbox-group")).toContainText("Second project host");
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
    const group = page.locator(r('[data-testid="inbox-group"][data-ticket="QST-0004"]'));
    await expect(group).toContainText("Doomed host");
    const chip = group.getByTestId("inbox-deleted-chip");
    await expect(chip).toBeVisible();
    await expect(chip).toHaveText("deleted");
    // Exactly one chip in the whole inbox — every other host is live.
    await expect(page.getByTestId("inbox-deleted-chip")).toHaveCount(1);
  });

  test("TCK-paa6: an inbox option click only chooses; Decide commits that option", async ({ page }) => {
    cli(["task", r("QST-0003"), "question", "add"], {
      input: '{"question":"Inbox mis-click safety with `code`?","suggestions":[{"text":"safe `a`"},{"text":"safe b"}]}',
    });
    await page.goto(`${p.base}/QST/q`);
    const row = page.locator('[data-testid="inbox-row"]').filter({ hasText: "Inbox mis-click safety" });
    await expect(row).toBeVisible();
    // Markdown renders inline in the row (no backticks).
    await expect(row.getByTestId("inbox-row-question").locator("code")).toHaveText("code");
    await row.click();
    const panel = page.getByTestId("inbox-panel");
    await expect(panel.getByTestId("q-option")).toHaveCount(2);
    await expect(panel.getByTestId("q-option").first().locator("code")).toHaveText("a");

    // A click on the option text alone must NOT commit.
    const writes = trackWrites(page);
    await panel.locator('[data-testid="q-option"][data-idx="1"]').getByTestId("q-option-title").click();
    await settle(page);
    expect(writes()).toEqual([]);
    expect(cli(["task", r("QST-0003"), "question", "list", "--status", "open"])).toContain("Inbox mis-click safety");

    // Decide commits exactly the chosen option (the second); the row
    // stays in place, struck through.
    await expect(panel.locator('[data-testid="q-option"][data-idx="1"]')).toHaveAttribute("aria-checked", "true");
    await panel.getByTestId("q-decide").click();
    await expect(row).toHaveAttribute("data-done", "true", { timeout: 15_000 });
    const answered = cli(["task", r("QST-0003"), "question", "list", "--status", "answered"]);
    expect(answered).toContain("Inbox mis-click safety");
    expect(answered).toContain("2 (1 approved)");
    await page.getByTestId("inbox-tab-waiting").click();
    await expect(page.locator('[data-testid="inbox-row"]').filter({ hasText: "Inbox mis-click safety" })).toHaveAttribute(
      "data-status",
      "answered",
    );
  });

  test("TCK-t8a2: inbox keyboard — j/k move the panel; a digit chooses, Enter decides, u undoes; o opens", async ({ page }) => {
    cli(["task", r("QST-0002"), "question", "add"], {
      input: [
        '{"question":"Keyboard first?","suggestions":[{"text":"kb one"},{"text":"kb two"}]}',
        '{"question":"Keyboard second?","suggestions":[{"text":"kb three"}]}',
      ].join("\n"),
    });
    await page.goto(`${p.base}/QST/q`);
    const rows = page.getByTestId("inbox-row");
    await expect(rows.first()).toHaveAttribute("aria-current", "true");
    const first = rows.filter({ hasText: "Keyboard first?" });
    const second = rows.filter({ hasText: "Keyboard second?" });
    await expect(first).toBeVisible();
    for (let i = 0; i < 10 && (await first.getAttribute("aria-current")) !== "true"; i++) {
      await page.keyboard.press("j");
    }
    await expect(first).toHaveAttribute("aria-current", "true");
    const firstQid = await first.getAttribute("data-qid");
    await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", firstQid!);
    expect(new URL(page.url()).searchParams.get("q")).toBe(firstQid);

    // A digit only CHOOSES: visible, nothing sent.
    const writes = trackWrites(page);
    await page.keyboard.press("2");
    await expect(page.locator('[data-testid="inbox-panel"] [data-testid="q-option"][data-idx="1"]')).toHaveAttribute(
      "aria-checked",
      "true",
    );
    await settle(page);
    expect(writes()).toEqual([]);

    // Enter decides: struck, then the panel moves on to the next row.
    await page.keyboard.press("Enter");
    await expect(first).toHaveAttribute("data-done", "true", { timeout: 15_000 });
    expect(cli(["task", r("QST-0002"), "question", "list", "--status", "answered"])).toContain("Keyboard first?");
    await expect(page.getByTestId("undo-toast")).toContainText("Decided “kb two”");
    await expect(second).toHaveAttribute("aria-current", "true");
    // u undoes it and returns to it.
    await page.keyboard.press("u");
    await expect(first).toHaveAttribute("aria-current", "true", { timeout: 15_000 });
    await expect(first).not.toHaveAttribute("data-done", "true");
    await expect
      .poll(() => cli(["task", r("QST-0002"), "question", "list", "--status", "open"]))
      .toContain("Keyboard first?");

    // o opens the selected question's ticket in the drawer (TCK-srfk);
    // at 1440px the drawer pushes the panel: the question stays whole.
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.keyboard.press("o");
    await expect(page.getByTestId("peek")).toBeVisible();
    await nextFrames(page);
    {
      const drawer = (await page.getByTestId("peek").boundingBox())!;
      const panel = page.getByTestId("inbox-panel");
      for (const part of [panel.getByTestId("q-decide"), panel.getByTestId("q-question")]) {
        const box = (await part.boundingBox())!;
        expect(box.x + box.width).toBeLessThanOrEqual(drawer.x);
      }
    }
    expect(new URL(page.url()).searchParams.get("peek")).toBe(r("QST-0002"));
    await expect(page.getByTestId("peek-from")).toContainText("opened from");
    await expect(page.getByTestId("inbox-panel").getByTestId("decision-panel")).toBeVisible(); // still beside it
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("peek")).toHaveCount(0);
    expect(new URL(page.url()).pathname).toBe("/QST/q"); // a second Esc would be the inbox's
    // Back closes it too (opening pushed one entry).
    await page.keyboard.press("o");
    await expect(page.getByTestId("peek")).toBeVisible();
    await page.goBack();
    await expect(page.getByTestId("peek")).toHaveCount(0);
    expect(new URL(page.url()).pathname).toBe("/QST/q");

    // The shortcut sheet documents the inbox keys.
    await page.goto(`${p.base}/QST/q`);
    await page.keyboard.press("?");
    await expect(page.getByTestId("shortcut-help")).toContainText("Move the panel to the next / previous question");
  });

  test("TCK-0099: the detail panel renders inline markdown in questions; a card and Decide commit", async ({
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

    // The second card, then Decide, commits exactly that option.
    await decide(card, 1);
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 15_000 });
    await expect(card.getByTestId("q-decided-choice")).toHaveText("No, only doing");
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

  test("TCK-6cbv: single choice — Change switches, Change to nothing is impossible, Clear empties the answer", async ({
    page,
  }) => {
    const [ticket, qid] = hostWithQuestion(
      "Switch host",
      '{"question":"Which cache?","suggestions":[{"text":"lru"},{"text":"lfu"}]}',
    );
    await page.goto(`${p.base}/QST/t/${ticket}?tab=questions`);
    const card = page.locator(`[data-testid="question-card"][data-qid="${qid}"]`);
    await decide(card, 0);
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 8000 });
    await expect(card.getByTestId("q-decided-choice")).toHaveText("lru");
    await card.getByTestId("q-change").click();
    await decide(card, 1);
    await expect(card.getByTestId("q-decided-choice")).toHaveText("lfu", { timeout: 8000 });
    expect(cli(["task", ticket, "question", "list", "--status", "answered"])).toContain("2 (1 approved)");

    // A free answer (CLI) beside the choice is the note; the web's Clear
    // empties it and the choice stays.
    cli(["task", ticket, "question", "answer", qid, "--text", "neither, for now"]);
    await expect(card.getByTestId("q-decided-note")).toHaveText("neither, for now", { timeout: 15_000 });
    await card.getByTestId("question-answer-clear").click();
    await expect(card.getByTestId("q-decided-note")).toHaveCount(0, { timeout: 8000 });
    // Withdraw the approval through the CLI: open again.
    cli(["task", ticket, "question", "unapprove", qid]);
    await expect(card).toHaveAttribute("data-status", "open", { timeout: 8000 });
    await expect(card.getByTestId("question-answer")).toHaveCount(0);
  });

  test("TCK-6cbv: multiple choice — checkboxes; Change drops one and adds another", async ({ page }) => {
    const [ticket, qid] = hostWithQuestion(
      "Toggle host",
      '{"question":"Which regions?","suggestions":[{"text":"eu"},{"text":"us"},{"text":"ap"}],"multiple":true}',
    );
    await page.goto(`${p.base}/QST/t/${ticket}?tab=questions`);
    const card = page.locator(`[data-testid="question-card"][data-qid="${qid}"]`);
    await expect(card.getByTestId("q-multi-hint")).toHaveText("No default: the agent waits for you.");
    await card.locator('[data-testid="q-option"][data-idx="0"]').click();
    await card.locator('[data-testid="q-option"][data-idx="2"]').click();
    await expect(card.getByTestId("q-decide")).toHaveText(/Decide: 2 chosen/);
    await card.getByTestId("q-decide").click();
    await expect(card).toHaveAttribute("data-status", "answered", { timeout: 8000 });
    await expect(card.getByTestId("q-decided-choice")).toHaveText("eu + ap");
    // Change: drop eu, add us — one approve, one unapprove.
    await card.getByTestId("q-change").click();
    await card.locator('[data-testid="q-option"][data-idx="0"]').click();
    await card.locator('[data-testid="q-option"][data-idx="1"]').click();
    await card.getByTestId("q-decide").click();
    await expect(card.getByTestId("q-decided-choice")).toHaveText("us + ap", { timeout: 8000 });
    expect(cli(["task", ticket, "question", "list", "--status", "answered"])).toContain("3 (2 approved)");
  });

  test("TCK-6cbv: Ask for more context from the inbox — Waiting on agent until the agent edits (SSE)", async ({
    page,
  }) => {
    const [ticket, qid] = hostWithQuestion(
      "Clarify host",
      '{"question":"Ship the beta?","suggestions":[{"text":"yes"},{"text":"no"}]}',
    );
    await page.goto(`${p.base}/QST/q?q=${qid}`);
    const row = page.locator(`[data-testid="inbox-row"][data-qid="${qid}"]`);
    await expect(row).toHaveAttribute("aria-current", "true", { timeout: 8000 });
    const panel = page.getByTestId("inbox-panel");
    // TCK-paa6: the clarify box opens on demand and takes the note.
    await panel.getByTestId("q-clarify-open").click();
    await panel.getByTestId("q-box-text").fill("Which beta — web or CLI?");
    await panel.getByTestId("q-box-send").click();
    await expect(row).toHaveAttribute("data-done", "true", { timeout: 8000 });
    expect(cli(["task", ticket, "question", "list"])).toContain("**clarify** · Ship the beta?");
    expect(cli(["task", ticket])).toContain(`${qid} clarify`);

    // It waits on the agent now: the Waiting tab shows the request.
    await page.getByTestId("inbox-tab-waiting").click();
    const item = page.locator(`[data-testid="inbox-item"][data-qid="${qid}"]`);
    await expect(item.getByTestId("inbox-clarify-meta")).toContainText("asked for more context");
    await expect(item.getByTestId("inbox-clarify-note")).toHaveText("Which beta — web or CLI?");
    await expect(item.getByTestId("inbox-close-open")).toHaveCount(0);
    await row.click();
    await expect(panel.getByTestId("q-status-clarify")).toContainText("Asked for more context");

    // The agent answers by editing; the question returns to To decide live.
    cli(["task", ticket, "question", "edit", qid], {
      input: '{"question":"Ship the web beta on Friday?","suggestions":[{"text":"yes"},{"text":"no"}]}',
    });
    await expect(item).toHaveCount(0, { timeout: 15_000 });
    await page.getByTestId("inbox-tab-decide").click();
    await expect(row).toContainText("Ship the web beta on Friday?");
    await row.click();
    await expect(panel.getByTestId("q-edited-marker")).toContainText("after you saw it");
  });

  test("TCK-rcvp: an agent's question, claim and edit read as the agent's; the web's answer does not", async ({ page }) => {
    const git = { GIT_CONFIG_COUNT: "1", GIT_CONFIG_KEY_0: "user.name", GIT_CONFIG_VALUE_0: "Ada" };
    const agent = { env: { TICKET_AGENT: "claude", ...git } };
    const id = cli(["task", "new", "Agent host"]).split(/\s/)[0]!;
    cli(["task", id, "question", "add"], {
      input: '{"question":"Keep the old flag?","suggestions":[{"text":"keep"},{"text":"drop"}]}',
      ...agent,
    });
    cli(["task", id, "claim"], agent);
    const listed = JSON.parse(cli(["task", id, "question", "list"], { json: true }));
    expect(listed.data.rows[0].asked_by).toBe("agent:claude for Ada");
    const qid: string = listed.data.rows[0].id;

    await page.goto(`${p.base}/QST/q/${qid}`);
    await expect(page.getByTestId("q-asked")).toContainText("asked by agent · claude, on behalf of Ada ·");
    cli(["task", id, "question", "edit", qid], {
      input: '{"question":"Keep the old flag for now?","suggestions":[{"text":"keep"},{"text":"drop"}]}',
      ...agent,
    });
    await expect(page.getByText("Edited by agent · claude, on behalf of Ada just now")).toBeVisible({ timeout: 8000 });
    // The web's own write is the server's actor, which is never an agent.
    await page.getByTestId("q-option").first().click();
    await page.getByTestId("q-decide").click();
    const answered = () =>
      JSON.parse(cli(["task", id, "question", "list", "--status", "answered"], { json: true })).data.rows;
    await expect.poll(() => answered().length).toBe(1);
    expect(answered()[0].answered_by ?? null).toBeNull();

    await page.goto(`${p.base}/QST/t/${id}`);
    await expect(page.getByTestId("meta-assignee")).toContainText("agent · claude, on behalf of Ada");
    await page.goto(`${p.base}/QST`);
    await expect(page.locator(`[data-id="${id}"] [data-testid="card-assignee"]`)).toHaveText("agent · claude");
  });

  test("TCK-y72z: Waiting on agent rows show their outcome, its date and the waiting time", async ({ page }) => {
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

    await page.goto(`${p.base}/QST/q?tab=waiting`);
    const free = page.locator(`[data-testid="inbox-item"][data-qid="${freeQid}"]`);
    const pick = page.locator(`[data-testid="inbox-item"][data-qid="${pickQid}"]`);
    await expect(free.getByTestId("q-outcome")).toBeVisible({ timeout: 8000 });
    await expect(free.getByTestId("q-outcome-answer")).toHaveText("Only the owner's own phone for now.");
    await expect(free.getByTestId("q-outcome-date")).toHaveText(/^\d{4}-\d{2}-\d{2}$/);
    await expect(free.getByTestId("q-outcome-waiting")).toHaveText("· waiting just now");
    await expect(pick.getByTestId("q-outcome-option")).toHaveText(/✓\s*Option 2 ·\s+sqlite/);
    await expect(pick.getByTestId("q-outcome-meta")).toContainText("answered");
  });
});

// TCK-t8a2: the v3 inbox — the triage list beside one decision panel,
// over a world of three tickets: one blocking question, one flagged for
// clarification, one answered on a ticket since moved to done.
test.describe("questions inbox v3 (spawned server, hermetic temp project)", () => {
  const p = useProject("QVT", () => {
    cli(["task", "new", "Blocking host"]); // QVT-0001
    cli(["task", "new", "Plain host"]); // QVT-0002
    cli(["task", "new", "Closed host"]); // QVT-0003
    cli(["task", r("QVT-0002"), "question", "add"], {
      input: '{"question":"Plain first?","suggestions":[{"text":"keep"},{"text":"drop","recommended":true}]}',
    }); // q-000001
    cli(["task", r("QVT-0001"), "question", "add"], {
      input: '{"question":"Blocking one?","blocking":true,"suggestions":[{"text":"go"},{"text":"stop"}]}',
    }); // q-000002
    cli(["task", r("QVT-0002"), "question", "add"], {
      input: '{"question":"Plain second?","suggestions":[{"text":"left"},{"text":"right"}]}',
    }); // q-000003
    cli(["task", r("QVT-0001"), "question", "add"], {
      input: '{"question":"Flagged one?","suggestions":[{"text":"a"},{"text":"b"}]}',
    }); // q-000004
    cli(["task", r("QVT-0001"), "question", "clarify", "q-000004", "--note", "Which a?"]);
    cli(["task", r("QVT-0003"), "question", "add"], {
      input: '{"question":"Closed one?","suggestions":[{"text":"x"}]}',
    }); // q-000005
    cli(["task", r("QVT-0003"), "question", "answer", "q-000005", "--text", "Only the owner's phone."]);
    cli(["task", r("QVT-0003"), "move", "done"]);
  });
  const { cli, r } = p;

  const rowOf = (page: Page, qid: string) => page.locator(r(`[data-testid="inbox-row"][data-qid="${qid}"]`));
  /** The question's status as the CLI sees it. */
  const status = (ticket: string, qid: string): string | undefined =>
    ["open", "answered", "resolved"].find((state) => {
      const json = JSON.parse(cli(["task", r(ticket), "question", "list", "--status", state], { json: true }));
      return json.data.rows.some((row: { id: string }) => row.id === r(qid));
    });

  test("grouped by ticket in triage order; row meta; the tab counts; the badge", async ({ page }) => {
    await page.goto(`${p.base}/QVT/q`);
    const groups = page.getByTestId("inbox-group");
    await expect(groups).toHaveCount(2);
    // The ticket holding the blocking question leads.
    await expect(groups.nth(0)).toHaveAttribute("data-ticket", r("QVT-0001"));
    await expect(groups.nth(1)).toHaveAttribute("data-ticket", r("QVT-0002"));
    const ids = await page.getByTestId("inbox-row").evaluateAll((els) => els.map((el) => el.getAttribute("data-qid")));
    expect(ids).toEqual([r("q-000002"), r("q-000001"), r("q-000003")]);
    await expect(rowOf(page, "q-000002").getByTestId("inbox-blocking")).toHaveText("● blocking");
    await expect(rowOf(page, "q-000001").getByTestId("inbox-blocking")).toHaveCount(0);
    await expect(rowOf(page, "q-000001").getByTestId("inbox-rec")).toHaveText("→ drop");
    await expect(rowOf(page, "q-000003").getByTestId("inbox-rec")).toHaveText("no recommendation · no context");
    await expect(page.getByTestId("inbox-tab-decide")).toHaveText(/To decide\s+3/);
    await expect(page.getByTestId("inbox-tab-waiting")).toHaveText(/Waiting on agent\s+2/);
    await expect(page.getByTestId("nav-questions-badge")).toHaveText("3");
    await expect(page.getByTestId("q-nav-pos")).toHaveText("1 of 3");
    // The question page walks the same order.
    await page.goto(r(`${p.base}/QVT/q/q-000001`));
    await expect(page.getByTestId("q-nav-pos")).toHaveText("2 of 3");
  });

  test("layout: side by side at 1024px, stacked at 800px, no horizontal scroll at 360px", async ({ page }) => {
    const boxes = async () => ({
      list: (await page.locator('nav.list[aria-label="Questions"]').boundingBox())!,
      panel: await page.getByTestId("inbox-panel").boundingBox(),
    });
    await page.setViewportSize({ width: 1024, height: 800 });
    await page.goto(`${p.base}/QVT/q`);
    await expect(page.getByTestId("decision-panel")).toBeVisible();
    let at = await boxes();
    expect(at.panel!.x).toBeGreaterThanOrEqual(at.list.x + at.list.width - 1);
    await page.setViewportSize({ width: 800, height: 800 });
    await expect.poll(async () => (await boxes()).panel!.y).toBeGreaterThanOrEqual(at.list.y + 10);
    at = await boxes();
    expect(at.panel!.y).toBeGreaterThanOrEqual(at.list.y + at.list.height - 1);
    await page.setViewportSize({ width: 360, height: 740 });
    await expect(page.getByTestId("inbox-panel")).toHaveCount(0); // the list alone
    await nextFrames(page);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
  });

  test("j/k move the panel; the URL keeps it across a reload without polluting Back", async ({ page }) => {
    await page.goto(`${p.base}/QVT`);
    await page.getByTestId("nav-questions").click();
    await expect(rowOf(page, "q-000002")).toHaveAttribute("aria-current", "true");
    await page.keyboard.press("j");
    await expect(rowOf(page, "q-000001")).toHaveAttribute("aria-current", "true");
    await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", r("q-000001"));
    await page.keyboard.press("j");
    await expect(page).toHaveURL(r(`${p.base}/QVT/q?q=q-000003`));
    await page.reload();
    await expect(rowOf(page, "q-000003")).toHaveAttribute("aria-current", "true");
    await page.getByTestId("inbox-tab-waiting").click();
    await page.getByTestId("inbox-closed-chip").click();
    await expect(page).toHaveURL(`${p.base}/QVT/q?tab=waiting&closed=1`);
    await page.reload();
    await expect(page.getByTestId("inbox-row")).toHaveCount(1);
    await expect(page.getByTestId("inbox-closed-chip")).toHaveAttribute("aria-pressed", "true");
    await page.goBack();
    await expect(page).toHaveURL(`${p.base}/QVT/board`);
  });

  test("Decide by card and by Enter, the struck row, auto-advance, and u undo — the CLI agrees", async ({ page }) => {
    await page.goto(`${p.base}/QVT/q`);
    const panel = page.getByTestId("inbox-panel");
    await panel.locator('[data-testid="q-option"][data-idx="0"]').click();
    await panel.getByTestId("q-decide").click();
    await expect(rowOf(page, "q-000002")).toHaveAttribute("data-done", "true", { timeout: 15_000 });
    await expect(page.getByTestId("undo-toast")).toContainText("Decided “go”");
    await expect.poll(() => status("QVT-0001", "q-000002")).toBe("answered");
    // The panel moves to the next question to decide.
    await expect(rowOf(page, "q-000001")).toHaveAttribute("aria-current", "true");
    await page.keyboard.press("2");
    await page.keyboard.press("Enter");
    await expect(rowOf(page, "q-000001")).toHaveAttribute("data-done", "true", { timeout: 15_000 });
    await expect.poll(() => status("QVT-0002", "q-000001")).toBe("answered");
    await expect(rowOf(page, "q-000003")).toHaveAttribute("aria-current", "true");
    await page.keyboard.press("u");
    await expect(rowOf(page, "q-000001")).toHaveAttribute("aria-current", "true", { timeout: 15_000 });
    await expect.poll(() => status("QVT-0002", "q-000001")).toBe("open");
    await expect(rowOf(page, "q-000001")).not.toHaveAttribute("data-done", "true");
    await expect(page.getByTestId("inbox-tab-decide")).toHaveText(/To decide\s+2/);
  });

  test("Waiting on agent: the closed-ticket chip filters; Close question confirms, then resolves", async ({ page }) => {
    await page.goto(`${p.base}/QVT/q`);
    await page.getByTestId("inbox-tab-waiting").click();
    await expect(page.getByTestId("inbox-row")).toHaveCount(3); // q-000002 (answered), q-000004 (flagged), q-000005
    const chip = page.getByTestId("inbox-closed-chip");
    await expect(chip).toHaveText("1 on a closed ticket");
    await chip.click();
    await expect(page.getByTestId("inbox-row")).toHaveCount(1);
    const item = page.locator(r('[data-testid="inbox-item"][data-qid="q-000005"]'));
    await expect(page.getByTestId("inbox-group-status")).toContainText("done");
    await expect(item.getByTestId("q-outcome-answer")).toHaveText("Only the owner's phone.");
    await expect(item.getByTestId("inbox-closed-warning")).toHaveText("The ticket is done but the question was never resolved.");
    const writes = trackWrites(page);
    await item.getByTestId("inbox-close-open").click();
    await expect(page.getByTestId("inbox-close-confirm")).toContainText(
      r("Close q-000005 without the agent resolving it? Your answer stays on the ticket, but no agent will be asked to act on it."),
    );
    await page.getByTestId("inbox-close-cancel").click();
    await settle(page);
    expect(writes()).toEqual([]);
    await item.getByTestId("inbox-close-open").click();
    await page.getByTestId("inbox-close-confirm-yes").click();
    await expect(item).toHaveCount(0, { timeout: 15_000 });
    await expect.poll(() => status("QVT-0003", "q-000005")).toBe("resolved");
    await expect(chip).toHaveCount(0);
  });

  test("SSE: a CLI ask joins To decide without moving the selection", async ({ page }) => {
    await page.goto(r(`${p.base}/QVT/q?q=q-000003`));
    await expect(rowOf(page, "q-000003")).toHaveAttribute("aria-current", "true");
    cli(["task", r("QVT-0002"), "question", "add"], {
      input: '{"question":"Live arrival?","blocking":true,"suggestions":[{"text":"in"},{"text":"out"}]}',
    }); // q-000006
    await expect(rowOf(page, "q-000006")).toBeVisible({ timeout: 8000 });
    await expect(page.getByTestId("inbox-tab-decide")).toHaveText(/To decide\s+3/);
    await expect(rowOf(page, "q-000003")).toHaveAttribute("aria-current", "true");
    await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", r("q-000003"));
  });

  test("the last decision shows Nothing to decide, with the waiting count and its button", async ({ page }) => {
    await page.goto(`${p.base}/QVT/q`);
    const panel = page.getByTestId("inbox-panel");
    for (let left = 3; left > 0; left--) {
      await expect(page.getByTestId("inbox-tab-decide")).toHaveText(new RegExp(`To decide\\s+${left}`), { timeout: 15_000 });
      const qid = await page.locator('[data-testid="inbox-row"][aria-current="true"]').getAttribute("data-qid");
      await panel.locator('[data-testid="q-option"][data-idx="0"]').click();
      await panel.getByTestId("q-decide").click();
      await expect(page.locator(`[data-testid="inbox-row"][data-qid="${qid}"]`)).toHaveAttribute("data-done", "true", {
        timeout: 15_000,
      });
    }
    const empty = page.getByTestId("nothing-to-decide");
    await expect(empty).toContainText("Nothing to decide in QVT", { timeout: 15_000 });
    await expect(page.getByTestId("nothing-waiting")).toHaveText("5 questions are waiting on the agent.");
    await page.getByTestId("nothing-show-waiting").click();
    await expect(page.getByTestId("inbox-tab-waiting")).toHaveAttribute("aria-selected", "true");
    await expect(page.getByTestId("inbox-row")).toHaveCount(5);
  });
});
