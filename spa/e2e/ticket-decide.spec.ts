// The ticket page's decide banner and side column (TCK-srfk) on a SPAWNED
// `ticket serve` over a HERMETIC temp project: one ticket with two open
// questions and a blocked-by link. The banner names the count and the
// first question; Decide opens the decision panel as a side column
// (`?decide=`) with the page narrowed and nothing dimmed; a card plus
// Decide lands (the CLI sees `answered`), the column advances to the
// second question, and closes after it; the Questions tab still lists
// both; `?decide=` deep-links and survives a reload; Back and Esc close
// it, Esc before leaving for the board.

import { expect, test, type Page } from "@playwright/test";
import { nextFrames, useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("ticket page decide banner and side column (spawned server, hermetic temp project)", () => {
  function ask(ticket: string, ...questions: unknown[]): string[] {
    const out = cli(["task", ticket, "question", "add"], {
      input: questions.map((question) => JSON.stringify(question)).join("\n"),
      json: true,
    });
    return (JSON.parse(out).data.rows as Array<{ id: string }>).map((row) => row.id);
  }

  let host = "";
  let other = "";
  let first = "";
  let second = "";
  let late = "";

  const p = useProject("TDC", () => {
    host = cli(["task", "new", "Decide host"]).split("\n")[0]!.trim();
    other = cli(["task", "new", "Upstream work"]).split("\n")[0]!.trim();
    cli(["task", host, "desc", "set"], { input: "## Problem\nThe host waits on two decisions.\n" });
    cli(["task", host, "link", "add", "blocked-by", other]);
    [first, second] = ask(
      host,
      { question: "Which store first?", suggestions: [{ text: "sqlite" }, { text: "files" }] },
      { question: "Which index next?", suggestions: [{ text: "fts" }, { text: "vector" }] },
    ) as [string, string];
  });
  const { cli } = p;

  const status = (qid: string): string => {
    for (const state of ["open", "answered", "resolved"]) {
      const rows = JSON.parse(cli(["task", host, "question", "list", "--status", state, "--json"])).data.rows as Array<{
        id: string;
      }>;
      if (rows.some((row) => row.id === qid)) return state;
    }
    return "missing";
  };
  const column = (page: Page) => page.getByTestId("decide-column");
  const decideParam = (page: Page) => new URL(page.url()).searchParams.get("decide");

  async function decide(page: Page, card: number): Promise<void> {
    await column(page).locator(`[data-card="${card}"]`).click();
    await column(page).getByTestId("q-decide").click();
  }

  test("the banner, Decide, a decision, the advance, and the close after the last", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${p.base}/TDC/t/${host}`);
    const banner = page.getByTestId("decide-banner");
    await expect(banner).toBeVisible();
    await expect(page.getByTestId("decide-banner-count")).toHaveText("2 open questions");
    await expect(page.getByTestId("decide-banner-title")).toHaveText(/Which store first\?/);
    await expect(page.getByTestId("decide-open")).toHaveText("Decide");

    // Decide: the side column on the first question, the page narrowed.
    const wide = (await page.locator(".decide-page").boundingBox())!.width;
    await page.getByTestId("decide-open").click();
    await expect(column(page).getByTestId("decision-panel")).toHaveAttribute("data-qid", first);
    expect(decideParam(page)).toBe(first);
    await expect(page.getByTestId("decide-open")).toHaveText("Deciding ▸");
    await expect(page.getByTestId("decide-open")).toHaveAttribute("aria-pressed", "true");
    await expect(column(page).getByTestId("q-ticket-line")).toHaveCount(0);
    await expect(column(page).getByTestId("q-nav-pos")).toHaveText("1 of 2");
    await nextFrames(page);
    const narrow = (await page.locator(".decide-page").boundingBox())!;
    const col = (await column(page).boundingBox())!;
    expect(narrow.width).toBeLessThan(wide);
    expect(col.x).toBeGreaterThanOrEqual(narrow.x + narrow.width - 1); // beside, not over
    // The description stays readable beside it.
    await expect(page.getByTestId("detail-sidebar")).toBeVisible();

    // A card plus Decide: the CLI sees it answered; the column advances.
    await decide(page, 1);
    await expect.poll(() => status(first), { timeout: 15_000 }).toBe("answered");
    await expect(page.getByTestId("undo-toast")).toContainText(`on ${host}`);
    await expect(column(page).getByTestId("decision-panel")).toHaveAttribute("data-qid", second, { timeout: 15_000 });
    expect(decideParam(page)).toBe(second);

    // The last one: the column closes; the banner goes; undo stays.
    await decide(page, 2);
    await expect.poll(() => status(second), { timeout: 15_000 }).toBe("answered");
    await expect(column(page)).toHaveCount(0, { timeout: 15_000 });
    await expect(banner).toHaveCount(0);
    expect(decideParam(page)).toBeNull();
    await expect(page.getByTestId("undo-toast")).toBeVisible();

    // The Questions tab still lists both, answered.
    await page.getByTestId("tab-questions").click();
    for (const qid of [first, second]) {
      await expect(page.locator(`[data-testid="question-card"][data-qid="${qid}"]`)).toHaveAttribute(
        "data-status",
        "answered",
      );
    }
  });

  test("?decide= cold-loads and survives a reload; Back closes; Esc closes before leaving", async ({ page }) => {
    [late] = ask(host, { question: "Ship it now?", suggestions: [{ text: "yes" }, { text: "no" }] }) as [string];
    await page.goto(`${p.base}/TDC/t/${host}?decide=${late}`);
    await expect(column(page).getByTestId("decision-panel")).toHaveAttribute("data-qid", late);
    await page.reload();
    await expect(column(page).getByTestId("decision-panel")).toHaveAttribute("data-qid", late);

    // Esc: the column first, then the board.
    await page.keyboard.press("Escape");
    await expect(column(page)).toHaveCount(0);
    expect(new URL(page.url()).pathname).toBe(`/TDC/t/${host}`);
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("board")).toBeVisible();

    // Back: opening pushed one entry, so Back closes it on the page.
    await page.goto(`${p.base}/TDC/t/${host}`);
    await page.getByTestId("decide-open").click();
    await expect(column(page)).toBeVisible();
    await page.goBack();
    await expect(column(page)).toHaveCount(0);
    expect(new URL(page.url()).pathname).toBe(`/TDC/t/${host}`);
    await expect(page.getByTestId("decide-banner")).toBeVisible();
  });
});
