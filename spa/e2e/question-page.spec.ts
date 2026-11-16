// The full-page question view (TCK-7v8m) on a SPAWNED `ticket serve` over
// a HERMETIC temp project, seeded through the CLI's JSONL with the rich
// TCK-97av keys (context, option detail, recommended, default, blocking,
// multiple). One walk, in order: deep link + header + layout, the j/k and
// arrow walk, click approve and digit+Enter approve (the CLI sees them),
// a multiple-choice question approving two options then "Done → next",
// a free answer, live updates from the CLI (M grows, an answer elsewhere
// raises a banner and never moves the reader), "Need more context",
// All caught up, the unknown and resolved qids, and the detail panel's
// "Open full page" link.

import { expect, test, type Page } from "@playwright/test";
import { settle, trackWrites, useProject } from "./fixture.ts";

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

  const page$ = (page: Page) => ({
    position: page.getByTestId("qp-walk-top").getByTestId("qp-position"),
    doc: page.getByTestId("qp-doc"),
    option: (idx: number) => page.locator(`[data-testid="q-option"][data-idx="${idx}"]`),
  });
  const pathOf = (page: Page) => new URL(page.url()).pathname;

  test("deep link: the header, the context and every option inline, in the agreed order", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${blocking}`);
    const $ = page$(page);
    await expect($.position).toHaveText("1 of 5 open");
    const meta = page.getByTestId("qp-meta");
    await expect(meta).toContainText(host);
    await expect(meta).toContainText("Adoption guard");
    await expect(meta.getByTestId("qp-blocking")).toHaveText("blocking");
    await expect(page.getByRole("heading", { level: 1 })).toContainText("refuse while the backlog");
    // Context: prose, a mermaid diagram and a table, full width.
    const context = page.getByTestId("q-context");
    await expect(context.locator("code").first()).toHaveText("git clone");
    await expect(context.getByTestId("md-diagram")).toBeVisible();
    await expect(context.locator("table")).toBeVisible();
    // One section per option: badges, the body as written, its own Approve.
    await expect(page.getByTestId("q-option")).toHaveCount(2);
    await expect($.option(0).getByTestId("q-badge-recommended")).toBeVisible();
    await expect($.option(0).getByTestId("q-badge-default")).toHaveText("default if unanswered");
    await expect($.option(0).locator('[data-testid="q-option-detail"] li')).toHaveCount(2);
    await expect($.option(1).getByTestId("q-badge-recommended")).toHaveCount(0);
    await expect($.option(0).getByTestId("q-option-approve")).toHaveText("✓ Approve option 1");
    await expect($.option(1).getByTestId("q-option-approve")).toHaveText("✓ Approve option 2");
    // The document reads top to bottom: question, context, options, none.
    const order = await page.evaluate(() =>
      [...document.querySelectorAll('[data-testid="q-question"], [data-testid="q-context"], [data-testid="q-option"], [data-testid="q-none"]')].map(
        (el) => el.getAttribute("data-testid"),
      ),
    );
    expect(order).toEqual(["q-question", "q-context", "q-option", "q-option", "q-none"]);
    await expect(page.getByTestId("q-none").getByTestId("q-clarify")).toHaveText("Need more context");
  });

  test("j/k and the arrows walk the inbox order without pushing history", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q`);
    await page.goto(`${p.base}/QPG/q/${blocking}`);
    const $ = page$(page);
    await expect($.position).toHaveText("1 of 5 open");
    await page.keyboard.press("j");
    await expect($.position).toHaveText("2 of 5 open");
    expect(pathOf(page)).toBe(`/QPG/q/${single}`);
    await page.keyboard.press("ArrowRight");
    await expect($.position).toHaveText("3 of 5 open");
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("k");
    await expect($.position).toHaveText("1 of 5 open");
    await page.keyboard.press("k"); // clamped
    await expect($.position).toHaveText("1 of 5 open");
    // Prev/next replace the entry: Back returns to the inbox.
    await page.goBack();
    await expect(page.getByTestId("questions-inbox")).toBeVisible();
  });

  test("a click approve advances at once; digit + Enter approves the pick", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${blocking}`);
    const $ = page$(page);
    await $.option(0).getByTestId("q-option-approve").click();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", single);
    await expect($.position).toHaveText("1 of 4 open");
    expect(cli(["task", host, "question", "list", "--status", "answered"])).toContain(blocking);

    // A digit only picks: the option's button takes the focus, nothing is sent.
    const writes = trackWrites(page);
    await page.keyboard.press("2");
    await expect($.option(1)).toHaveAttribute("data-picked", "true");
    await expect($.option(1).getByTestId("q-pick-hint")).toHaveText("↵ to approve · esc to cancel");
    await expect($.option(1).getByTestId("q-option-approve")).toBeFocused();
    await settle(page);
    expect(writes()).toEqual([]);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", multiple);
    const answered = cli(["task", other, "question", "list", "--status", "answered"]);
    expect(answered).toContain(single);
    expect(answered).toContain("2 (1 approved)");
  });

  test("multiple choice: each Approve adds without moving; Done → next advances", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${multiple}`);
    const $ = page$(page);
    await expect(page.getByTestId("q-multiple")).toHaveText("Multiple choice — pick any");
    await expect(page.getByTestId("q-done")).toHaveCount(0);
    await $.option(0).getByTestId("q-option-approve").click();
    await expect($.option(0).getByTestId("q-option-approved")).toBeVisible();
    await expect($.option(0).getByTestId("q-option-undo")).toHaveText("Remove");
    await $.option(2).getByTestId("q-option-approve").click();
    await expect(page.getByTestId("q-option-approved")).toHaveCount(2);
    expect(pathOf(page)).toBe(`/QPG/q/${multiple}`); // never advanced
    await expect(page.getByTestId("qp-banner")).toHaveCount(0); // our own writes raise no banner
    expect(cli(["task", other, "question", "list", "--status", "answered"])).toContain("3 (2 approved)");
    await page.getByTestId("q-done").click();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", free);
  });

  test("a free answer advances", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${free}`);
    await page.getByTestId("q-answer-text").fill("Nothing else — ship it.");
    await page.getByTestId("q-answer-send").click();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", clarify);
    expect(cli(["task", other, "question", "list", "--status", "answered"])).toContain(free);
  });

  test("live: a CLI ask grows M in place; Need more context advances to it", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${clarify}`);
    const $ = page$(page);
    await expect($.position).toHaveText("1 of 1 open");
    [late] = ask(host, { question: "Late arrival?", suggestions: [{ text: "fine" }, { text: "later" }] }) as [string];
    await expect($.position).toHaveText("1 of 2 open", { timeout: 15_000 });
    expect(pathOf(page)).toBe(`/QPG/q/${clarify}`);

    await page.getByTestId("q-answer-text").fill("Which beta — web or CLI?");
    await page.getByTestId("q-clarify").click();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", late);
    expect(cli(["task", other, "question", "list"])).toContain("**clarify** · Ship the beta?");
  });

  test("an answer from elsewhere raises a banner and never moves; the last decision shows All caught up", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/${late}`);
    const $ = page$(page);
    await expect($.position).toHaveText("1 of 1 open");
    const [last] = ask(other, { question: "One more?", suggestions: [{ text: "ok" }] });
    await expect($.position).toHaveText("1 of 2 open", { timeout: 15_000 });
    cli(["task", host, "question", "approve", late, "--suggestion", "2"]);
    await expect(page.getByTestId("qp-banner")).toContainText("Answered in another session", { timeout: 15_000 });
    expect(pathOf(page)).toBe(`/QPG/q/${late}`);
    await expect($.position).toHaveText("answered · 1 open");
    await expect($.option(1).getByTestId("q-option-approved")).toBeVisible();

    await page.getByTestId("qp-banner-next").click();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", last!);
    await page.getByTestId("q-option-approve").click();
    const caught = page.getByTestId("qp-caught-up");
    await expect(caught).toContainText("All caught up");
    await expect(caught).toContainText("You approved option 1");
    await caught.getByRole("link", { name: "← Questions" }).click();
    await expect(page.getByTestId("questions-inbox")).toBeVisible();
  });

  test("unknown and resolved qids show their own states", async ({ page }) => {
    await page.goto(`${p.base}/QPG/q/q-nope`);
    await expect(page.getByTestId("qp-notfound")).toContainText("No question q-nope in QPG");
    await page.goto(`${p.base}/QPG/q/${settled}`);
    await expect(page.getByTestId("qp-resolved")).toBeVisible();
    await expect(page.getByTestId("q-option-approve")).toHaveCount(0);
    await expect(page.getByTestId("q-none")).toHaveCount(0);
    await expect(page.getByTestId("qp-walk-top").getByTestId("qp-position")).toContainText("resolved");
  });

  test("the detail panel's Open full page link lands on the question", async ({ page }) => {
    const [fresh] = ask(other, { question: "From the detail panel?", suggestions: [{ text: "yes" }] });
    await page.goto(`${p.base}/QPG/t/${other}?tab=questions`);
    const card = page.locator(`[data-testid="question-card"][data-qid="${fresh}"]`);
    await expect(card.getByTestId("question-decision")).toBeVisible();
    await card.getByTestId("question-open-page").click();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", fresh!);
    expect(pathOf(page)).toBe(`/QPG/q/${fresh}`);
  });
});
