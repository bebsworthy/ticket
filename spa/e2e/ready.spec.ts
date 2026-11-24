// The Ready filter and the marks of what holds a ticket back (TCK-p3gf) —
// MUTATING, so it runs against a SPAWNED `ticket serve` on a HERMETIC temp
// project (`useProject`).
//
// Covers: which cards Ready keeps (blocked, blocked through the parent,
// waiting on a question, claimed and closed ones go), the badge texts, the
// filter carried over Board, List, Timeline and Streams, live changes, the
// detail page's strip, a new ticket under the filter, a phone's width. Set
// TICKET_E2E_SHOTS=<dir> to also save review screenshots.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { devices, expect, test, type Locator, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { card, column } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";

test.describe.configure({ mode: "serial" });

async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

test.describe("ready filter (spawned server, hermetic project)", () => {
  let qid = "";
  const p = useProject("RDY", () => {
    cli(["task", "new", "Schema first", "--status", "todo", "--theme", "core"]); // RDY-0001: claimed
    cli(["task", "new", "Needs the schema", "--status", "todo"]); // RDY-0002: blocked
    cli(["task", "new", "Feature", "--status", "backlog"]); // RDY-0003: blocked
    cli(["task", "new", "Slice of the feature", "--status", "backlog", "--parent", r("RDY-0003")]); // RDY-0004: blocked via 0003
    cli(["task", "new", "Which way to go", "--status", "todo"]); // RDY-0005: blocking question
    cli(["task", "new", "Free to go", "--status", "todo"]); // RDY-0006
    cli(["task", "new", "A second one", "--status", "idea"]); // RDY-0007: a question that does not block
    cli(["task", "new", "Already shipped", "--status", "done"]); // RDY-0008
    cli(["task", "new", "Two things in the way", "--status", "todo", "--theme", "core"]); // RDY-0009
    for (const id of ["RDY-0002", "RDY-0003", "RDY-0009"]) {
      cli(["task", r(id), "link", "add", "blocked-by", r("RDY-0001")]);
    }
    cli(["task", r("RDY-0009"), "link", "add", "blocked-by", r("RDY-0006")]);
    ask("RDY-0005", { question: "Left or right?", blocking: true });
    ask("RDY-0009", { question: "Both at once?", blocking: true });
    ask("RDY-0007", { question: "A better name?" });
    qid = questions("RDY-0005")[0]!;
    cli(["task", r("RDY-0001"), "claim"], { env: { TICKET_ACTOR: "agent-a" } });
    cli(["stream", "set"], { input: "## A\n- RDY-0001\n- RDY-0002\n## B\n- RDY-0006\n" });
  });
  const { cli, r } = p;

  function ask(id: string, question: Record<string, unknown>): void {
    cli(["task", r(id), "question", "add"], { input: JSON.stringify(question) });
  }
  function questions(id: string): string[] {
    const { rows } = JSON.parse(cli(["task", r(id), "question", "list"], { json: true })).data as {
      rows: { id: string }[];
    };
    return rows.map((row) => row.id);
  }

  const blocked = (page: Page, id: string): Locator => card(page, r(id)).getByTestId("blocked-indicator");
  const waiting = (page: Page, id: string): Locator => card(page, r(id)).getByTestId("card-waiting");
  const ids = (scope: Page | Locator, testid: string): Promise<string[]> =>
    scope.getByTestId(testid).evaluateAll((els) => els.map((el) => (el as HTMLElement).dataset.id ?? "").sort());
  const real = (...list: string[]): string[] => list.map(r).sort();

  test("the badges name what holds a card back", async ({ page }) => {
    await page.goto(`${p.base}/RDY`);
    await expect(blocked(page, "RDY-0002")).toHaveAttribute("title", r("blocked by RDY-0001 · Schema first"));
    await expect(blocked(page, "RDY-0004")).toHaveAttribute(
      "title",
      r("blocked by RDY-0001 · Schema first (via RDY-0003)"),
    );
    await expect(blocked(page, "RDY-0009")).toHaveAttribute("title", /RDY-\w+ · Schema first; RDY-\w+ · Free to go|RDY-\w+ · Free to go; RDY-\w+ · Schema first/);
    await expect(waiting(page, "RDY-0005")).toHaveText("waiting on you");
    await expect(waiting(page, "RDY-0005")).toHaveAttribute("title", /Left or right\?/);
    await expect(waiting(page, "RDY-0007")).toHaveCount(0);
    await expect(blocked(page, "RDY-0005")).toHaveCount(0);
    await shot(page, "board-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "board-dark");
  });

  test("Ready keeps what can start now, across every view", async ({ page }) => {
    await page.goto(`${p.base}/RDY`);
    await expect(card(page, r("RDY-0002"))).toBeVisible();
    await page.getByTestId("filter-ready").click();
    await expect(page).toHaveURL(`${p.base}/RDY/board?ready=1`);
    await expect(page.getByTestId("ticket-card")).toHaveCount(2);
    expect(await ids(page, "ticket-card")).toEqual(real("RDY-0006", "RDY-0007"));
    await expect(column(page, "todo").getByRole("heading")).toContainText("1");
    await expect(page.getByTestId("closed-toggle")).toContainText("0"); // a closed ticket is never ready
    await shot(page, "board-ready-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "board-ready-dark");
    await page.emulateMedia({ colorScheme: "light" });

    await page.getByTestId("nav-list").click();
    await expect(page).toHaveURL(`${p.base}/RDY/list?ready=1`);
    await expect(page.getByTestId("ticket-card")).toHaveCount(2);
    expect(await ids(page, "ticket-card")).toEqual(real("RDY-0006", "RDY-0007"));
    await shot(page, "list-ready-light");

    await page.getByTestId("nav-timeline").click();
    await expect(page).toHaveURL(`${p.base}/RDY/timeline?ready=1`);
    await expect(page.getByTestId("history-row")).toHaveCount(1); // an idea has no bar by default
    expect(await ids(page, "history-row")).toEqual(real("RDY-0006"));

    await page.getByTestId("nav-streams").click();
    await expect(page).toHaveURL(`${p.base}/RDY/streams?ready=1`);
    await expect(page.getByTestId("streams-card")).toHaveCount(1);
    expect(await ids(page, "streams-card")).toEqual(real("RDY-0006"));
    await expect(page.getByTestId("streams-none-item")).toHaveCount(0);
    await shot(page, "streams-ready-light");

    await page.getByTestId("filter-clear").click();
    await expect(page.getByTestId("streams-card")).toHaveCount(3);
    await expect(page.getByTestId("filter-ready")).toHaveAttribute("aria-pressed", "false");
  });

  test("Ready follows answers, links and claims live", async ({ page }) => {
    await page.goto(`${p.base}/RDY?ready=1`);
    await expect(page.getByTestId("ticket-card")).toHaveCount(2);
    cli(["task", r("RDY-0005"), "question", "answer", qid, "--text", "left"]);
    await expect(card(page, r("RDY-0005"))).toBeVisible();
    cli(["task", r("RDY-0002"), "link", "remove", "blocked-by", r("RDY-0001")]);
    await expect(card(page, r("RDY-0002"))).toBeVisible();
    cli(["task", r("RDY-0006"), "claim"], { env: { TICKET_ACTOR: "agent-b" } });
    await expect(card(page, r("RDY-0006"))).toHaveCount(0);
    // Put back for the tests below.
    cli(["task", r("RDY-0006"), "unclaim"], { env: { TICKET_ACTOR: "agent-b" } });
    cli(["task", r("RDY-0002"), "link", "add", "blocked-by", r("RDY-0001")]);
    ask("RDY-0005", { question: "Now what?", blocking: true });
    await expect(card(page, r("RDY-0002"))).toHaveCount(0);
    await expect(card(page, r("RDY-0005"))).toHaveCount(0);
  });

  test("a new ticket stays in view under Ready", async ({ page }) => {
    await page.goto(`${p.base}/RDY?ready=1`);
    await expect(card(page, r("RDY-0006"))).toBeVisible();
    await page.keyboard.press("c");
    await page.getByTestId("composer-title").fill("Just thought of it");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("ticket-card").filter({ hasText: "Just thought of it" })).toBeVisible();
    await expect(page).toHaveURL(`${p.base}/RDY/board?ready=1`);
  });

  test("the detail page's strip: inherited blockers, a question, nothing in the way", async ({ page }) => {
    await page.goto(r(`${p.base}/RDY/t/RDY-0009`));
    const strip = page.getByTestId("relations-readiness");
    await expect(strip).toContainText("Waiting on you");
    await expect(strip.getByTestId("readiness-blocker")).toHaveCount(2);
    expect(await ids(strip, "readiness-blocker")).toEqual(real("RDY-0001", "RDY-0006"));
    await strip.scrollIntoViewIfNeeded();
    await shot(page, "detail-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "detail-dark");
    await page.goto(r(`${p.base}/RDY/t/RDY-0004`));
    await expect(strip).toContainText(r("via RDY-0003"));
    await strip.scrollIntoViewIfNeeded();
    await shot(page, "detail-inherited-dark");
    await strip.getByTestId("readiness-blocker").click();
    await expect(page).toHaveURL(r(`${p.base}/RDY/t/RDY-0001`));
    await expect(strip).toHaveText("Not blocked"); // claimed, so not ready either
    await page.goto(r(`${p.base}/RDY/t/RDY-0006`));
    await expect(strip).toHaveText("Ready to start");
  });

  test("phone: the filter row, the cards and the rows fit", async ({ browser }) => {
    const { defaultBrowserType: _, ...phone } = devices["iPhone 13"];
    const context = await browser.newContext(phone);
    const page = await context.newPage();
    const fits = async (): Promise<void> => {
      const width = page.viewportSize()!.width;
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    };
    await page.goto(`${p.base}/RDY`);
    await expect(waiting(page, "RDY-0009")).toBeVisible();
    await fits();
    await shot(page, "phone-board-light");
    await page.goto(`${p.base}/RDY/list`);
    await expect(waiting(page, "RDY-0009")).toBeVisible();
    await fits();
    // The title keeps room beside both badges.
    const title = (await card(page, r("RDY-0009")).getByTestId("card-title").boundingBox())!;
    expect(title.width).toBeGreaterThan(60);
    await shot(page, "phone-list-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await page.getByTestId("filter-ready").tap();
    await expect(card(page, r("RDY-0002"))).toHaveCount(0);
    await expect(card(page, r("RDY-0006"))).toBeVisible();
    await shot(page, "phone-list-ready-dark");
    await fits();
    await page.goto(r(`${p.base}/RDY/t/RDY-0009`));
    await page.getByTestId("relations-readiness").scrollIntoViewIfNeeded();
    await fits();
    await shot(page, "phone-detail-dark");
    await context.close();
  });
});
