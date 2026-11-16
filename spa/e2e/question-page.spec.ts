// The full-page question view (TCK-7v8m) on a SPAWNED `ticket serve` over
// a HERMETIC temp project, seeded through the CLI's JSONL with the rich
// TCK-97av keys (context, option detail, recommended, default, blocking,
// multiple). TCK-paa6: the page renders the decision panel. One walk, in
// order: deep link + layout (no preselect, inactive Decide), the j/k and
// arrow walk, a card click + Decide and its Undo, digit + Enter, arrows on
// cards and a note, a multiple-choice Decide, an own-words answer and `u`,
// live updates and clarify with Withdraw, an agent edit's "after you saw
// it" marker, the banner and Nothing to decide, the legacy one-paragraph
// question, the unknown and resolved qids, and the detail panel's "Open
// full page" link. The CLI checks every write.

import { expect, test, type Page } from "@playwright/test";
import { nextFrames, settle, trackWrites, useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("question page (spawned server, hermetic temp project)", () => {
  /** Ask on `ticket` (JSONL lines); returns the new qids in order. */
  function ask(ticket: string, ...questions: unknown[]): string[] {
    const out = cli(["task", ticket, "question", "add"], {
      input: questions.map((question) => JSON.stringify(question)).join("\n"),
      json: true,
    });
    return (JSON.parse(out).data.rows as Array<{ id: string }>).map((row) => row.id);
  }

  let host = "";
  let other = "";
  let blocking = "";
  let single = "";
  let multiple = "";
  let free = "";
  let clarify = "";
  let settled = "";
  let late = "";

  const p = useProject("QPG", () => {
    host = cli(["task", "new", "Adoption guard"]).split("\n")[0]!.trim();
    other = cli(["task", "new", "Cache layer"]).split("\n")[0]!.trim();
    cli(["task", host, "desc", "set"], {
      input: "## Problem\nWrites before the first sync leave the database holding one ticket.\n",
    });
    [single, multiple, free, clarify] = ask(
      other,
      { question: "Which cache?", suggestions: [{ text: "lru" }, { text: "lfu" }] },
      {
        question: "Which regions?",
        suggestions: [{ text: "eu" }, { text: "us" }, { text: "ap" }],
        multiple: true,
      },
      { question: "Anything else to say?" },
      { question: "Ship the beta?", suggestions: [{ text: "yes" }, { text: "no" }] },
    ) as [string, string, string, string];
    // Asked last, listed first: blocking questions lead the walk.
    [blocking] = ask(host, {
      question: "Should a change refuse while the backlog isn't adopted yet?",
      context: [
        "After `git clone` the ticket files are on disk but the database is empty.",
        "",
        "```mermaid",
        "graph LR",
        "  Clone-->Sync-->Board",
        "```",
        "",
        "| State | Board |",
        "|---|---|",
        "| unadopted | one card |",
      ].join("\n"),
      suggestions: [
        { text: "Refuse until sync", detail: "Every write exits 2 until the first sync.\n\n- safest\n- one more command", recommended: true },
        { text: "Allow, keep warning", detail: "Writes proceed; every command warns." },
      ],
      default: 1,
      blocking: true,
    }) as [string];
    [settled] = ask(other, { question: "Settled long ago?", suggestions: [{ text: "yes" }] }) as [string];
    cli(["task", other, "question", "approve", settled, "--suggestion", "1"]);
    cli(["task", other, "question", "resolve", settled]);
  });
  const { cli } = p;

  type Row = {
    id: string;
    status: string;
    answer: { text: string } | null;
    clarify: { note: string | null } | null;
    suggestions: Array<{ approved: boolean }>;
  };
  /** The question as the CLI sees it (any status). */
  function seen(ticket: string, qid: string): { status: string; approved: number[]; answer: string | null; clarify: Row["clarify"] } {
    for (const status of ["open", "answered", "resolved"]) {
      const rows = JSON.parse(cli(["task", ticket, "question", "list", "--status", status, "--json"])).data.rows as Row[];
      const row = rows.find((candidate) => candidate.id === qid);
      if (row) {
        return {
          status: row.status,
          approved: row.suggestions.flatMap((suggestion, index) => (suggestion.approved ? [index + 1] : [])),
          answer: row.answer?.text ?? null,
          clarify: row.clarify,
        };
      }
    }
    throw new Error(`no question ${qid} on ${ticket}`);
  }

  const page$ = (page: Page) => ({
    position: page.getByTestId("q-nav-pos"),
    doc: page.getByTestId("qp-doc"),
    option: (idx: number) => page.locator(`[data-testid="q-option"][data-idx="${idx}"]`),
    decide: page.getByTestId("q-decide"),
    at: page.getByTestId("question-page"),
  });
  const pathOf = (page: Page) => new URL(page.url()).pathname;

  test("deep link: the panel, the context and the option cards, with nothing chosen", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${blocking}`);
    const $ = page$(page);
    await expect($.position).toHaveText("1 of 5");
    const line = page.getByTestId("q-ticket-line");
    await expect(line).toContainText(host);
    await expect(line).toContainText("Adoption guard");
    await expect(page.getByTestId("q-ticket-id")).toHaveAttribute("aria-label", `Open ticket ${host}: Adoption guard`);
    await expect(page.getByTestId("q-blocking")).toHaveText("● blocking");
    await expect(page.getByRole("heading", { level: 1 })).toContainText("refuse while the backlog");
    // Context: prose, a mermaid diagram and a table, full width.
    const context = page.getByTestId("q-context");
    await expect(context.locator("code").first()).toHaveText("git clone");
    await expect(context.getByTestId("md-diagram")).toBeVisible();
    await expect(context.locator("table")).toBeVisible();
    // Option cards: badges, the body as written, nothing chosen.
    await expect(page.getByTestId("q-option")).toHaveCount(2);
    await expect(page.getByRole("radiogroup", { name: "Options" })).toBeVisible();
    await expect($.option(0).getByTestId("q-badge-recommended")).toHaveText("Recommended");
    await expect($.option(0).getByTestId("q-badge-default")).toHaveText("Default if unanswered");
    await expect($.option(0).locator('[data-testid="q-option-detail"] li')).toHaveCount(2);
    await expect($.option(1).getByTestId("q-badge-recommended")).toHaveCount(0);
    await expect(page.locator('[data-testid="q-option"][aria-checked="true"]')).toHaveCount(0);
    await expect($.decide).toBeDisabled();
    await expect($.decide).toHaveText("Choose an option");
    await expect(page.getByTestId("q-default-hint")).toHaveText("If nobody answers, the agent proceeds with option 1.");
    // The panel reads top to bottom: question, context, cards, decide row.
    const order = await page.evaluate(() =>
      [...document.querySelectorAll('[data-testid="q-question"], [data-testid="q-context"], [data-testid="q-option"], [data-testid="q-decide-row"]')].map(
        (el) => el.getAttribute("data-testid"),
      ),
    );
    expect(order).toEqual(["q-question", "q-context", "q-option", "q-option", "q-decide-row"]);
    await expect(page.getByTestId("q-clarify-open")).toContainText("Ask for more context");
    await expect(page.getByTestId("q-box")).toHaveCount(0); // boxes open on demand
  });

  test("j/k and the arrows walk the inbox order without pushing history", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q`);
    await page.goto(`${p.base}/QPG/q/${blocking}`);
    const $ = page$(page);
    await expect($.position).toHaveText("1 of 5");
    await page.keyboard.press("j");
    await expect($.position).toHaveText("2 of 5");
    expect(pathOf(page)).toBe(`/QPG/q/${single}`);
    await page.keyboard.press("ArrowRight");
    await expect($.position).toHaveText("3 of 5");
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("k");
    await expect($.position).toHaveText("1 of 5");
    await page.keyboard.press("k"); // clamped
    await expect($.position).toHaveText("1 of 5");
    // Prev/next replace the entry: Back returns to the inbox.
    await page.goBack();
    await expect(page.getByTestId("questions-inbox")).toBeVisible();
  });

  test("a card click and Decide advance after the pause; Undo restores it; 1 then Enter decides", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${blocking}`);
    const $ = page$(page);
    // A click only chooses: nothing is sent.
    const writes = trackWrites(page);
    await $.option(1).click();
    await expect($.option(1)).toHaveAttribute("aria-checked", "true");
    await expect($.decide).toHaveText(/Decide: Allow, keep warning/);
    await settle(page);
    expect(writes()).toEqual([]);
    await $.decide.click();
    await expect($.at).toHaveAttribute("data-qid", single);
    expect(seen(host, blocking)).toMatchObject({ status: "answered", approved: [2], answer: null });
    // The undo toast, within its 8 s: the CLI sees it open again.
    const toast = page.getByTestId("undo-toast");
    await expect(toast).toContainText(`Decided “Allow, keep warning” on ${host}`);
    await toast.getByTestId("undo-run").click();
    await expect($.at).toHaveAttribute("data-qid", blocking);
    await expect(toast).toHaveCount(0);
    expect(seen(host, blocking)).toMatchObject({ status: "open", approved: [], answer: null });
    // 1 then Enter (focus on no card or button) decides.
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await page.keyboard.press("1");
    await expect($.option(0)).toHaveAttribute("aria-checked", "true");
    await page.keyboard.press("Enter");
    await expect($.at).toHaveAttribute("data-qid", single);
    expect(seen(host, blocking)).toMatchObject({ status: "answered", approved: [1] });
    await expect($.position).toHaveText("1 of 4");
  });

  test("arrows move between cards and choose; a note rides along with Decide", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${single}`);
    const $ = page$(page);
    await $.option(0).click();
    await expect($.option(0)).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect($.option(1)).toBeFocused();
    await expect($.option(1)).toHaveAttribute("aria-checked", "true");
    await expect($.option(0)).toHaveAttribute("aria-checked", "false");
    // Enter on a card only selects it; nothing is sent.
    await page.keyboard.press("Enter");
    expect(pathOf(page)).toBe(`/QPG/q/${single}`);
    await page.keyboard.press("a");
    await expect(page.getByTestId("q-box")).toHaveAttribute("data-box", "note");
    await page.getByTestId("q-box-text").fill("small heap, please");
    await $.decide.click();
    await expect($.at).toHaveAttribute("data-qid", multiple);
    expect(seen(other, single)).toMatchObject({ status: "answered", approved: [2], answer: "small heap, please" });
  });

  test("multiple choice: checkboxes, Decide counts them, one approve each", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${multiple}`);
    const $ = page$(page);
    await expect(page.getByRole("group", { name: "Options" })).toBeVisible();
    await expect(page.getByTestId("q-multi-hint")).toHaveText("No default: the agent waits for you.");
    await expect($.decide).toHaveText("Choose one or more");
    await $.option(0).click();
    await $.option(2).click();
    await expect($.decide).toHaveText(/Decide: 2 chosen/);
    await $.decide.click();
    await expect($.at).toHaveAttribute("data-qid", free);
    expect(seen(other, multiple)).toMatchObject({ status: "answered", approved: [1, 3] });
    await expect(page.getByTestId("qp-banner")).toHaveCount(0); // our own writes raise no banner
  });

  test("an own-words answer advances; u undoes it", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${free}`);
    const $ = page$(page);
    await expect(page.getByTestId("q-thin")).toContainText("The agent gave no context for this question.");
    await page.getByTestId("q-answer-open").click();
    await page.getByTestId("q-box-text").fill("Nothing else — ship it.");
    await page.getByTestId("q-box-send").click();
    await expect($.at).toHaveAttribute("data-qid", clarify);
    expect(seen(other, free)).toMatchObject({ status: "answered", answer: "Nothing else — ship it." });
    await page.keyboard.press("u");
    await expect($.at).toHaveAttribute("data-qid", free);
    await expect.poll(() => seen(other, free).status).toBe("open");
    expect(seen(other, free).answer).toBeNull();
    // Answer it again for the rest of the walk.
    await page.keyboard.press("a");
    await page.getByTestId("q-box-text").fill("Nothing else — ship it.");
    await page.keyboard.press("ControlOrMeta+Enter");
    await expect($.at).toHaveAttribute("data-qid", clarify);
  });

  test("live: a CLI ask grows M in place; Ask for more context advances; Withdraw clears the flag", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${clarify}`);
    const $ = page$(page);
    await expect($.position).toHaveText("1 of 1");
    [late] = ask(host, { question: "Late arrival?", suggestions: [{ text: "fine" }, { text: "later" }] }) as [string];
    await expect($.position).toHaveText("1 of 2", { timeout: 15_000 });
    expect(pathOf(page)).toBe(`/QPG/q/${clarify}`);

    await page.keyboard.press("c");
    await page.getByTestId("q-box-text").fill("Which beta — web or CLI?");
    await page.getByTestId("q-box-send").click();
    await expect($.at).toHaveAttribute("data-qid", late);
    expect(seen(other, clarify).clarify?.note).toBe("Which beta — web or CLI?");

    await page.goto(`${p.base}/QPG/q/${clarify}`);
    const strip = page.getByTestId("q-status-clarify");
    await expect(strip).toContainText("Asked for more context");
    await expect(strip.getByTestId("q-clarify-note")).toHaveText("Which beta — web or CLI?");
    await expect(page.getByTestId("q-option")).toHaveCount(0);
    await strip.getByTestId("q-unclarify").click();
    await expect(page.getByTestId("q-option")).toHaveCount(2);
    expect(seen(other, clarify).clarify).toBeNull();
  });

  test("an agent edit after a clarify returns the question marked edited after you saw it", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${clarify}`);
    await expect(page.getByTestId("q-option")).toHaveCount(2); // loaded: the panel owns the keys
    await page.keyboard.press("c");
    await page.getByTestId("q-box-text").fill("Web or CLI?");
    await page.getByTestId("q-box-send").click();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", late);
    cli(["task", other, "question", "edit", clarify], {
      input: JSON.stringify({ question: "Ship the web beta?", context: "Web only; the CLI ships later.", suggestions: [{ text: "yes" }, { text: "no" }] }),
    });
    await page.goto(`${p.base}/QPG/q/${clarify}`);
    await expect(page.getByTestId("q-edited-marker")).toContainText("after you saw it");
    await expect(page.getByTestId("q-question")).toContainText("Ship the web beta?");
    // Decide it, to leave only the late question waiting.
    await page.keyboard.press("1");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", late);
  });

  test("an answer from elsewhere raises a banner and never moves; the last decision shows Nothing to decide", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${late}`);
    const $ = page$(page);
    await expect($.position).toHaveText("1 of 1");
    const [last] = ask(other, { question: "One more?", suggestions: [{ text: "ok" }] });
    await expect($.position).toHaveText("1 of 2", { timeout: 15_000 });
    cli(["task", host, "question", "approve", late, "--suggestion", "2"]);
    await expect(page.getByTestId("qp-banner")).toContainText("Answered in another session", { timeout: 15_000 });
    expect(pathOf(page)).toBe(`/QPG/q/${late}`);
    await expect($.position).toHaveText("answered · 1 to decide");
    await expect(page.getByTestId("q-decided-choice")).toHaveText("later");
    await expect(page.getByTestId("q-change")).toBeVisible();

    await page.getByTestId("qp-banner-next").click();
    await expect($.at).toHaveAttribute("data-qid", last!);
    await $.option(0).click();
    await $.decide.click();
    const caught = page.getByTestId("qp-caught-up");
    await expect(caught).toContainText("Nothing to decide in QPG");
    await expect(caught).toContainText("You decided: ok.");
    await expect(caught.getByTestId("nothing-waiting")).toBeVisible();
    await page.getByTestId("qp-back").click();
    await expect(page.getByTestId("questions-inbox")).toBeVisible();
  });

  test("a legacy one-paragraph question splits, and its (recommended) text shows as the badge", async ({ page }) => {
    const [legacy] = ask(host, {
      question: "There is only Classic. Where should the second layout come from? Choose one, and I'll file it.",
      suggestions: [{ text: "Design one — same fields (recommended)" }, { text: "Import one" }],
    });
    await page.goto(`${p.base}/QPG/q/${legacy}`);
    await expect(page.getByTestId("q-question")).toHaveText(/Where should the second layout come from\?\s*$/);
    await expect(page.getByTestId("q-context")).toContainText("Choose one, and I'll file it.");
    await expect(page.getByTestId("q-split-note")).toBeVisible();
    await expect(page.getByTestId("q-option").first().getByTestId("q-badge-recommended")).toBeVisible();
    await expect(page.getByTestId("q-option").first().getByTestId("q-option-detail")).toHaveText("same fields");
    await expect(page.getByTestId("q-rec-note")).toBeVisible();
    cli(["task", host, "question", "answer", legacy!, "--text", "later"]);
  });

  test("unknown and resolved qids show their own states", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/q-nope`);
    await expect(page.getByTestId("qp-notfound")).toContainText("No question q-nope in QPG");
    await page.goto(`${p.base}/QPG/q/${settled}`);
    await expect(page.getByTestId("qp-resolved")).toBeVisible();
    await expect(page.getByTestId("q-decide-row")).toHaveCount(0);
    await expect(page.getByTestId("q-change")).toHaveCount(0);
    await expect(page.getByTestId("q-decided-meta")).toContainText("resolved");
    await expect(page.getByTestId("q-nav-pos")).toContainText("resolved");
  });

  test("the detail panel's Open full page link lands on the question", async ({ page }) => {
    const [fresh] = ask(other, { question: "From the detail panel?", suggestions: [{ text: "yes" }] });
    await page.goto(`${p.base}/QPG/t/${other}?tab=questions`);
    const card = page.locator(`[data-testid="question-card"][data-qid="${fresh}"]`);
    await expect(card.getByTestId("decision-panel")).toBeVisible();
    await card.getByTestId("question-open-page").click();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", fresh!);
    expect(pathOf(page)).toBe(`/QPG/q/${fresh}`);
  });

  test("TCK-srfk: o opens the ticket drawer from the page; a linkified id swaps it; Esc returns, then leaves; Back closes", async ({
    page,
  }) => {
    cli(["task", host, "link", "add", "blocked-by", other]);
    const [drawerQ] = ask(host, {
      question: "Peek before deciding?",
      context: `It waits on ${other} first.`,
      suggestions: [{ text: "peek" }, { text: "skip" }],
    });
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${p.base}/QPG/q/${drawerQ}`);
    await expect(page.getByTestId("decision-panel")).toHaveAttribute("data-qid", drawerQ!);
    await page.keyboard.press("o");
    const drawer = page.getByTestId("peek");
    await expect(drawer).toBeVisible();
    // At 1440px the drawer pushes the page: the question stays whole.
    await nextFrames(page);
    const edge = (await drawer.boundingBox())!.x;
    for (const part of [page.getByTestId("q-decide"), page.getByTestId("q-question")]) {
      const box = (await part.boundingBox())!;
      expect(box.x + box.width).toBeLessThanOrEqual(edge);
    }
    expect(new URL(page.url()).searchParams.get("peek")).toBe(host);
    await expect(drawer.getByTestId("peek-from")).toHaveText(new RegExp(`Ticket\\s*· opened from\\s*${drawerQ}`));
    await expect(drawer.getByTestId("detail-from-question")).toContainText(`you are deciding ${drawerQ}`);
    await expect(drawer.getByTestId("relations-panel")).toContainText(other);
    // The panel stays visible to the drawer's left; nothing is dimmed.
    await expect(page.getByTestId("qp-doc")).toBeVisible();
    // A linkified id in the context swaps the drawer in place.
    await page.getByTestId("q-context").locator("a.tid", { hasText: other }).click();
    await expect(drawer.getByTestId("detail")).toBeVisible();
    await expect.poll(() => new URL(page.url()).searchParams.get("peek")).toBe(other);
    await expect(drawer.getByTestId("peek-from")).toContainText(drawerQ!);
    // Esc: the drawer first, focus back to the question; then the page's own.
    await page.keyboard.press("Escape");
    await expect(drawer).toHaveCount(0);
    expect(pathOf(page)).toBe(`/QPG/q/${drawerQ}`);
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("questions-inbox")).toBeVisible();
    // Back closes a drawer (it pushed one entry).
    await page.goto(`${p.base}/QPG/q/${drawerQ}`);
    await page.getByTestId("q-open-ticket").click();
    await expect(drawer).toBeVisible();
    await page.goBack();
    await expect(drawer).toHaveCount(0);
    expect(pathOf(page)).toBe(`/QPG/q/${drawerQ}`);
    cli(["task", host, "question", "answer", drawerQ!, "--text", "done peeking"]);
  });
});
