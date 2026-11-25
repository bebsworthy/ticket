// The query language in the find field (TCK-yj16) — against a SPAWNED
// `ticket serve` on a HERMETIC temp project (`useProject`).
//
// Covers: a query narrows the board and the other views, the URL and a
// reload keep it, the chips apply on top, an error keeps the last result,
// live changes, a new ticket, the table of keys, plain words without a
// request, a phone's width. Set TICKET_E2E_SHOTS=<dir> to also save review
// screenshots.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { devices, expect, test, type Locator, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { card } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";

test.describe.configure({ mode: "serial" });

async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

test.describe("queries in the find field (spawned server, hermetic project)", () => {
  const p = useProject("QRY", () => {
    cli(["task", "new", "Login page", "--status", "doing", "--theme", "core"]); // QRY-0001
    cli(["task", "new", "Reset a password", "--status", "todo", "--theme", "core"]); // QRY-0002: blocked
    cli(["task", "new", "Session list", "--status", "todo"]); // QRY-0003: blocked
    cli(["task", "new", "Something else", "--status", "idea"]); // QRY-0004
    cli(["task", "new", "Shipped long ago", "--status", "done"]); // QRY-0005
    for (const id of ["QRY-0002", "QRY-0003"]) cli(["task", r(id), "link", "add", "blocked-by", r("QRY-0001")]);
    cli(["stream", "set"], { input: "## A\n- QRY-0001\n- QRY-0002\n## B\n- QRY-0003\n" });
  });
  const { cli, r } = p;

  const find = (page: Page): Locator => page.getByTestId("filter-text");
  const problem = (page: Page): Locator => page.getByTestId("filter-problem");
  const cards = (page: Page): Locator => page.getByTestId("ticket-card");
  const ids = (scope: Page, testid: string): Promise<string[]> =>
    scope.getByTestId(testid).evaluateAll((els) => els.map((el) => (el as HTMLElement).dataset.id ?? "").sort());
  const real = (...list: string[]): string[] => list.map(r).sort();
  /** The query requests the page makes from now on. */
  function asked(page: Page): string[] {
    const list: string[] = [];
    page.on("request", (request) => {
      const url = new URL(request.url());
      if (url.pathname.endsWith("/query")) list.push(url.searchParams.get("q") ?? "");
    });
    return list;
  }

  test("a query narrows the board; the URL, a reload and the other views keep it; clear", async ({ page }) => {
    await page.goto(`${p.base}/QRY`);
    await expect(cards(page)).toHaveCount(4);
    await find(page).pressSequentially("is:blocked");
    await expect(page).toHaveURL(`${p.base}/QRY/board?q=is%3Ablocked`);
    await expect(cards(page)).toHaveCount(2);
    expect(await ids(page, "ticket-card")).toEqual(real("QRY-0002", "QRY-0003"));
    await expect(page.getByTestId("filter-count")).toHaveText("1 filter");
    await expect(problem(page)).toHaveCount(0);
    await shot(page, "board-light");

    await page.reload();
    await expect(find(page)).toHaveValue("is:blocked");
    await expect(cards(page)).toHaveCount(2);
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "board-dark");
    await page.emulateMedia({ colorScheme: "light" });

    await page.getByTestId("nav-list").click();
    await expect(page).toHaveURL(`${p.base}/QRY/list?q=is%3Ablocked`);
    await expect(cards(page)).toHaveCount(2);
    await page.getByTestId("nav-timeline").click();
    await expect(page.getByTestId("history-row")).toHaveCount(2);
    expect(await ids(page, "history-row")).toEqual(real("QRY-0002", "QRY-0003"));
    await page.reload();
    await expect(page.getByTestId("history-row")).toHaveCount(2);
    await page.getByTestId("nav-streams").click();
    await expect(page.getByTestId("streams-card")).toHaveCount(2);
    expect(await ids(page, "streams-card")).toEqual(real("QRY-0002", "QRY-0003"));

    // The chips apply on top.
    await page.getByTestId("nav-board").click();
    await page.getByTestId("filter-theme").selectOption("core");
    await expect(cards(page)).toHaveCount(1);
    expect(await ids(page, "ticket-card")).toEqual(real("QRY-0002"));

    await page.getByTestId("filter-clear").click();
    await expect(cards(page)).toHaveCount(4);
    await expect(page).toHaveURL(`${p.base}/QRY/board`);
  });

  test("a query reaches the closed column", async ({ page }) => {
    await page.goto(`${p.base}/QRY?q=status:done`);
    await expect(page.getByTestId("closed-toggle")).toContainText("1");
    await expect(cards(page)).toHaveCount(0);
    await find(page).fill("status:done theme:core");
    await expect(page.getByTestId("board-empty-text")).toContainText("status:done theme:core");
  });

  test("an error shows once the typing rests, and the last result stays", async ({ page }) => {
    await page.clock.install();
    await page.goto(`${p.base}/QRY`);
    await expect(cards(page)).toHaveCount(4);
    const requests = asked(page);
    await find(page).pressSequentially("is:blocked");
    await page.clock.runFor(400);
    await expect(cards(page)).toHaveCount(2);
    expect(requests).toEqual(["is:blocked"]);

    await find(page).pressSequentially(" status:");
    const answer = page.waitForResponse((response) => response.status() === 422);
    await page.clock.runFor(400);
    await answer;
    await expect(problem(page)).toHaveCount(0);
    await page.clock.runFor(600);
    await expect(problem(page)).toContainText("status: needs a value");
    await expect(problem(page)).toContainText("todo, doing");
    await expect(find(page)).toHaveAttribute("aria-invalid", "true");
    await expect(cards(page)).toHaveCount(2);
    await shot(page, "error-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "error-dark");

    await find(page).pressSequentially("todo");
    await page.clock.runFor(400);
    await expect(problem(page)).toHaveCount(0);
    expect(requests).toEqual(["is:blocked", "is:blocked status:", "is:blocked status:todo"]);

    await find(page).fill("under:zzzz");
    await page.clock.runFor(400);
    await page.clock.runFor(600);
    await expect(problem(page)).toContainText("zzzz");
    await find(page).fill("");
    await expect(problem(page)).toHaveCount(0);
    await expect(cards(page)).toHaveCount(4);
  });

  test("a page opened with a bad query shows every ticket and the error", async ({ page }) => {
    await page.goto(`${p.base}/QRY?q=is:wat`);
    await expect(problem(page)).toContainText("wat");
    await expect(cards(page)).toHaveCount(4);
    await expect(find(page)).toHaveValue("is:wat");
  });

  test("plain words ask for no query, and a colon alone makes none", async ({ page }) => {
    await page.clock.install();
    await page.goto(`${p.base}/QRY`);
    await expect(cards(page)).toHaveCount(4);
    const requests = asked(page);
    await find(page).pressSequentially("login");
    await expect(cards(page)).toHaveCount(1);
    await find(page).fill("TODO: http://example.com");
    await page.clock.runFor(2000);
    await expect(cards(page)).toHaveCount(0);
    await expect(problem(page)).toHaveCount(0);
    expect(requests).toEqual([]);
  });

  test("the result follows live changes, and a new ticket shows", async ({ page }) => {
    await page.goto(`${p.base}/QRY/timeline?q=assignee:none -is:blocked status:todo`);
    await expect(page.getByTestId("history-empty")).toBeVisible();
    cli(["task", r("QRY-0003"), "link", "remove", "blocked-by", r("QRY-0001")]);
    await expect(page.getByTestId("history-row")).toHaveCount(1);
    expect(await ids(page, "history-row")).toEqual(real("QRY-0003"));
    cli(["task", r("QRY-0003"), "link", "add", "blocked-by", r("QRY-0001")]);
    await expect(page.getByTestId("history-row")).toHaveCount(0);

    // A comment's event is no task event.
    cli(["task", r("QRY-0002"), "desc", "set"], { input: "some words\n" });
    await page.goto(`${p.base}/QRY/board?q=is:blocked has:comments`);
    await expect(page.getByTestId("board-empty-text")).toBeVisible();
    cli(["task", r("QRY-0002"), "comment", "add", "--target", "desc", "--from", "L1-C1", "--to", "L1-C5"], {
      input: "See this.",
    });
    await expect(card(page, r("QRY-0002"))).toBeVisible();

    // Kept by the query: the filter stays. Not kept: it goes.
    await page.goto(`${p.base}/QRY/board?q=-is%3Ablocked`);
    await expect(cards(page)).toHaveCount(2);
    await page.keyboard.press("c");
    await page.getByTestId("composer-title").fill("Free as a bird");
    await page.keyboard.press("Enter");
    await expect(cards(page).filter({ hasText: "Free as a bird" })).toBeVisible();
    await expect(page).toHaveURL(`${p.base}/QRY/board?q=-is%3Ablocked`);
    await find(page).fill("is:blocked");
    await expect(cards(page)).toHaveCount(2);
    await find(page).blur();
    await page.keyboard.press("c");
    await page.getByTestId("composer-title").fill("Nothing blocks me");
    await page.keyboard.press("Enter");
    await expect(cards(page).filter({ hasText: "Nothing blocks me" })).toBeVisible();
    await expect(page).toHaveURL(`${p.base}/QRY/board`);
  });

  test("? opens the table of keys", async ({ page }) => {
    await page.goto(`${p.base}/QRY`);
    await expect(cards(page).first()).toBeVisible();
    await page.getByTestId("query-help").click();
    const panel = page.getByTestId("query-help-panel");
    await expect(panel.getByRole("row")).toHaveCount(17);
    await expect(panel).toContainText("blocked-by:");
    await shot(page, "keys-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "keys-dark");
    await page.keyboard.press("Escape");
    await expect(panel).toHaveCount(0);
    await expect(page.getByTestId("query-help")).toBeFocused();
  });

  test("phone: the field, the error line and the table fit", async ({ browser }) => {
    const { defaultBrowserType: _, ...phone } = devices["iPhone 13"];
    const context = await browser.newContext(phone);
    const page = await context.newPage();
    const fits = async (): Promise<void> => {
      const width = page.viewportSize()!.width;
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    };
    await page.goto(`${p.base}/QRY?q=has:wat`);
    await expect(problem(page)).toContainText("wat");
    await fits();
    const field = (await find(page).boundingBox())!;
    const line = (await problem(page).boundingBox())!;
    const theme = (await page.getByTestId("filter-theme").boundingBox())!;
    expect(line.y).toBeGreaterThanOrEqual(field.y + field.height - 1);
    expect(theme.y).toBeGreaterThanOrEqual(line.y + line.height - 1);
    await shot(page, "phone-error-light");
    await page.getByTestId("query-help").tap();
    const panel = page.getByTestId("query-help-panel");
    await expect(panel).toBeVisible();
    const box = (await panel.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(page.viewportSize()!.width);
    await fits();
    await shot(page, "phone-keys-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "phone-keys-dark");
    await page.keyboard.press("Escape");
    await expect(panel).toHaveCount(0);
    await shot(page, "phone-error-dark");
    await context.close();
  });
});
