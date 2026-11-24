// Plan view e2e (TCK-0138) — on a SPAWNED `ticket serve` over a HERMETIC
// temp project (never the dogfood; the stale.spec.ts shape): a plan written
// on the CLI renders as steps of unfinished work (TCK-6bqf), finished
// streams folded into the Done block, the nav tab reaches it,
// and a CLI write (a status move, a stream claim) reaches the open view
// through SSE without a reload.

import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("plan view (spawned server, hermetic temp project)", () => {
  const p = useProject("PLN", () => {
    for (const title of ["Schema", "Store", "Api", "Spa", "Docs", "Left out"]) {
      cli(["task", "new", title, "--status", "todo"]);
    }
    cli(["plan", "set"], {
      input: "## A\n- PLN-0001\n- PLN-0002\n## B after A\n- PLN-0003\n## C after A\n- PLN-0004\n## D after B, C\n- PLN-0005\n",
    });
  });
  const { cli, r } = p;

  test("the nav tab opens the plan: steps, ordered cards, unplanned side list", async ({ page }) => {
    await page.goto(`${p.base}/PLN`);
    await page.getByTestId("nav-plan").click();
    await expect(page).toHaveURL(`${p.base}/PLN/plan`);
    await expect(page.getByTestId("nav-plan")).toHaveAttribute("aria-current", "page");
    await expect(page.getByTestId("plan-step")).toHaveCount(3);
    await expect(page.getByTestId("plan-step").first()).toContainText("Ready now");
    const second = page.getByTestId("plan-step").nth(1);
    await expect(second.getByTestId("plan-stream")).toHaveCount(2);
    const a = page.locator('[data-testid="plan-stream"][data-stream="A"]');
    await expect(a.getByTestId("plan-stream-state")).toHaveText("Ready");
    await expect(a.getByTestId("plan-card")).toHaveCount(2);
    await expect(a.getByTestId("plan-card").first()).toHaveAttribute("data-id", r("PLN-0001"));
    await expect(a.getByTestId("plan-card").first()).toHaveAttribute("aria-current", "step");
    const d = page.locator('[data-testid="plan-stream"][data-stream="D"]');
    await expect(d.getByTestId("plan-stream-state")).toHaveText("Waiting");
    await expect(d.getByTestId("plan-stream-state")).toHaveAttribute("title", "Waiting on A, B, C");
    await expect(d.locator('[aria-current="step"]')).toHaveCount(0);
    // The page never scrolls sideways.
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await expect(page.getByTestId("plan-unplanned-item")).toHaveCount(1);
    await expect(page.getByTestId("plan-unplanned")).toContainText("Left out");
  });

  test("a card opens its ticket in the peek; another swaps it; Esc and Back close; ⌘-click keeps the link (TCK-rxzg)", async ({
    page,
  }) => {
    await page.goto(`${p.base}/PLN/plan`);
    const card = (id: string) => page.locator(`[data-testid="plan-card"][data-id="${r(id)}"]`);
    const peek = page.getByTestId("plan-peek");
    await card("PLN-0001").click();
    await expect(page).toHaveURL(r(`${p.base}/PLN/plan?peek=PLN-0001`));
    await expect(peek.getByTestId("detail")).toContainText("Schema");
    await card("PLN-0002").click();
    await expect(page).toHaveURL(r(`${p.base}/PLN/plan?peek=PLN-0002`));
    await expect(peek.getByTestId("detail")).toContainText("Store");
    await page.keyboard.press("Escape");
    await expect(peek).toHaveCount(0);
    await expect(page).toHaveURL(`${p.base}/PLN/plan`);
    // The side list too; Back closes it, Forward opens it again.
    await page.getByTestId("plan-unplanned-item").click();
    await expect(peek.getByTestId("detail")).toContainText("Left out");
    await page.goBack();
    await expect(peek).toHaveCount(0);
    await page.goForward();
    await expect(peek.getByTestId("detail")).toContainText("Left out");
    await page.reload();
    await expect(peek.getByTestId("detail")).toContainText("Left out");
    await page.keyboard.press("Escape");
    await expect(page).toHaveURL(`${p.base}/PLN/plan`);
    const [tab] = await Promise.all([
      page.context().waitForEvent("page"),
      card("PLN-0001").click({ modifiers: ["ControlOrMeta"] }),
    ]);
    await expect(tab).toHaveURL(r(`${p.base}/PLN/t/PLN-0001`));
    await tab.close();
    await expect(peek).toHaveCount(0);
    // The full page goes back to Plan.
    await card("PLN-0001").click();
    await page.getByTestId("plan-peek-full").click();
    await expect(page).toHaveURL(r(`${p.base}/PLN/t/PLN-0001`));
    await expect(page.getByTestId("nav-plan")).toHaveAttribute("aria-current", /.+/);
  });

  test("the shared filters hide tickets; clearing shows them again (TCK-rxzg)", async ({ page }) => {
    cli(["task", r("PLN-0002"), "update"], { input: '{"theme":"storage","release":2}' });
    await page.goto(`${p.base}/PLN/board`);
    await page.getByTestId("filter-theme").selectOption("storage");
    await page.getByTestId("nav-plan").click();
    await expect(page).toHaveURL(`${p.base}/PLN/plan?theme=storage`);
    await expect(page.getByTestId("plan-card")).toHaveCount(1);
    const a = page.locator('[data-testid="plan-stream"][data-stream="A"]');
    await expect(a.getByTestId("plan-stream-hidden")).toHaveText("1 hidden by filters, including Next");
    await expect(a.getByTestId("plan-stream-progress")).toHaveText("0/2 done");
    await expect(page.getByTestId("plan-summary")).toContainText("4 streams");
    await expect(page.getByTestId("plan-unplanned")).toContainText("1 hidden by filters");
    // Releases come from the whole plan; a Then step keeps its heading.
    await expect(page.getByTestId("filter-release").locator("option")).toHaveText(["All releases", "R2"]);
    await page.getByTestId("filter-theme").selectOption("");
    await page.getByTestId("filter-text").fill("docs");
    await expect(page.getByTestId("plan-step")).toHaveCount(1);
    await expect(page.getByTestId("plan-step")).toContainText("Then");
    await expect(page.getByTestId("plan-step")).not.toContainText("Ready now");
    // A peek keeps the filters in its URL.
    await page.getByTestId("plan-card").click();
    await expect(page).toHaveURL(r(`${p.base}/PLN/plan?q=docs&peek=PLN-0005`));
    await page.keyboard.press("Escape");
    await expect(page).toHaveURL(`${p.base}/PLN/plan?q=docs`);
    await page.getByTestId("filter-text").fill("no such ticket");
    await expect(page.getByTestId("plan-nothing")).toBeVisible();
    await page.getByTestId("plan-clear").click();
    await expect(page).toHaveURL(`${p.base}/PLN/plan`);
    await expect(page.getByTestId("plan-card")).toHaveCount(5);
  });

  test("CLI writes reach the open view live (status move, stream claim)", async ({ page }) => {
    await page.goto(`${p.base}/PLN/plan`);
    const a = page.locator('[data-testid="plan-stream"][data-stream="A"]');
    await expect(a.getByTestId("plan-stream-progress")).toHaveText("0/2 done");
    cli(["task", r("PLN-0001"), "move", "done"]);
    await expect(a.getByTestId("plan-stream-progress")).toHaveText("1/2 done", { timeout: 5000 });
    // The done ticket folds under the open one (TCK-svpd); an opened fold
    // stays open through live updates.
    await expect(a.getByTestId("plan-card").first()).toHaveAttribute("data-id", r("PLN-0002"));
    await expect(a.getByTestId("plan-card").first()).toHaveAttribute("aria-current", "step");
    const finished = a.locator(`[data-id="${r("PLN-0001")}"]`);
    await expect(finished).toBeHidden();
    await a.getByTestId("plan-finished").getByText("1 done").click();
    await expect(finished).toBeVisible();
    cli(["plan", "claim", "A"], { env: { TICKET_ACTOR: "agent-e2e" } });
    await expect(a.getByTestId("plan-stream-claim")).toContainText("agent-e2e", { timeout: 5000 });
    await expect(a.getByTestId("plan-stream-state")).toHaveText("Active");
    await expect(finished).toBeVisible();
    // Finishing A folds it into the Done block and moves B and C up to Ready now.
    cli(["task", r("PLN-0002"), "move", "done"]);
    const done = page.getByTestId("plan-done");
    await expect(done.locator('[data-stream="A"]')).toHaveCount(1, { timeout: 5000 });
    // One line per done stream, its tickets on a click.
    await done.locator("summary").first().click();
    await expect(done.locator('[data-stream="A"] summary')).toContainText("2/2");
    await expect(finished).toBeHidden();
    await done.locator('[data-stream="A"] summary').click();
    await expect(finished).toBeVisible();
    const ready = page.getByTestId("plan-step").first();
    await expect(ready.locator('[data-testid="plan-stream"]')).toHaveCount(2);
    await expect(ready.locator('[data-stream="B"] [data-met="true"]')).toContainText("A");
    cli(["plan", "clear"]);
    await expect(page.getByTestId("plan-empty")).toBeVisible({ timeout: 5000 });
  });
});

// TCK-ecm6: long blocker lists squeezed a compact row's title to nothing
// and ran out of the card; blockers the plan order implies are not shown.
test.describe("plan blockers (spawned server, hermetic temp project)", () => {
  const p = useProject("PLB", () => {
    for (let n = 1; n <= 10; n += 1) cli(["task", "new", `Ticket number ${n} with a fairly long title to cut`, "--status", "todo"]);
    cli(["plan", "set"], {
      input: [
        "## base",
        "- PLB-0001",
        "## a-parallel-stream-with-a-rather-long-name-of-its-own",
        ...[2, 3, 4, 5, 6, 7, 8].map((n) => `- PLB-000${n}`),
        "## late after base",
        "- PLB-0009",
        "- PLB-0010",
        "",
      ].join("\n"),
    });
    for (const n of [2, 3, 4, 5, 6, 7, 8]) cli(["task", "PLB-0009", "link", "add", "blocked-by", `PLB-000${n}`]);
    cli(["task", "PLB-0010", "link", "add", "blocked-by", "PLB-0001"]);
    cli(["task", "PLB-0010", "link", "add", "blocked-by", "PLB-0009"]);
    cli(["task", "PLB-0010", "update"], { input: JSON.stringify({ assignee: "an-agent-with-a-very-long-name-indeed" }) });
  });
  const { cli, r } = p;

  for (const width of [320, 375, 1440]) {
    test(`titles keep their line and nothing leaves the card at ${width}px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${p.base}/PLB/plan`);
      const late = page.locator('[data-testid="plan-stream"][data-stream="late"]');
      const gaps = late.locator(r('[data-id="PLB-0009"]')).getByTestId("plan-card-out-of-order");
      for (const n of [2, 3, 4, 5, 6, 7, 8]) await expect(gaps).toContainText(r(`PLB-000${n}`));
      await expect(gaps).toContainText(" (a-parallel-stream-with-a-rather-long-name-of-its-own) · not in plan order");
      // Implied by the plan (upstream stream, earlier ticket): not shown.
      await expect(late.locator(r('[data-id="PLB-0010"]'))).not.toContainText("blocked by");
      const boxes = await late.evaluate((article) => {
        const right = article.getBoundingClientRect().right;
        return [...article.querySelectorAll<HTMLElement>('[data-testid="plan-card"]')].map((card) => ({
          title: card.querySelector(".title")!.getBoundingClientRect().width,
          sameLine:
            Math.abs(card.querySelector(".title")!.getBoundingClientRect().top - card.querySelector(".id")!.getBoundingClientRect().top) < 6,
          over: Math.max(...[...card.querySelectorAll("span")].map((el) => el.getBoundingClientRect().right)) - right,
          scrolls: card.scrollWidth - card.clientWidth,
        }));
      });
      expect(boxes).toHaveLength(2);
      for (const box of boxes) {
        expect(box.title).toBeGreaterThan(40);
        expect(box.sameLine).toBe(true);
        expect(box.over).toBeLessThanOrEqual(0);
        expect(box.scrolls).toBeLessThanOrEqual(0);
      }
      // Against the set width: innerWidth grows with the overflow on a phone.
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    });
  }
});
