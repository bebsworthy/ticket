// The activity page (TCK-9trw) — MUTATING, so it runs against a SPAWNED
// `ticket serve` on a HERMETIC temp project (`useProject`). The server writes
// as Ada; the CLI calls are another's.
//
// Covers: what is done elsewhere shows up live, newest first; the links and
// the way back; the filters; "Show more"; a phone's width. Set TICKET_E2E_SHOTS=<dir> to also save review screenshots.

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { devices, expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";

test.describe.configure({ mode: "serial" });

async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    await page.screenshot({ path: join(shots, `${name}-${colorScheme}.png`) });
  }
  await page.emulateMedia({ colorScheme: "light" });
}

test.describe("activity (spawned server, hermetic project)", () => {
  const p = useProject("ACT", () => undefined, { env: { TICKET_ACTOR: "Ada" } });
  const { cli, r } = p;
  const agent = { env: { TICKET_ACTOR: "agent:claude for Ada" } };
  const bob = { env: { TICKET_ACTOR: "bob" } };
  const rows = (page: Page) => page.getByTestId("activity-row");

  test("create, move with a reason, comment, answer: four rows, newest first, live", async ({ page }) => {
    await page.goto(`${p.base}/ACT/board`);
    await page.getByTestId("nav-activity").click();
    await expect(page).toHaveURL(`${p.base}/ACT/activity`);
    await expect(page.getByTestId("nav-activity")).toHaveAttribute("aria-current", "page");
    await expect(page.getByTestId("activity-none")).toHaveText("Nothing has happened yet.");

    cli(["task", "new", "Schema first", "--status", "todo"], agent); // ACT-0001
    await expect(rows(page)).toHaveText([r("agent · claude created ACT-0001 Schema first")].map(clock));
    cli(["task", r("ACT-0001"), "desc", "set"], { input: "One line.\n" });
    cli(["task", r("ACT-0001"), "move", "doing", "--reason", "the API is ready"], agent);
    cli(["task", r("ACT-0001"), "comment", "add", "--target", "desc", "--from", "L1-C1", "--to", "L1-C3"], {
      ...bob,
      input: "Is one enough?",
    });
    // Stamps are whole seconds: a later one than the comment's.
    await page.waitForTimeout(1_100);
    cli(["task", r("ACT-0001"), "question", "add"], { ...agent, input: JSON.stringify({ question: "Left or right?" }) });
    const qid = r("q-000001");
    cli(["task", r("ACT-0001"), "question", "answer", qid, "--text", "Left."], bob);
    // The question is the fifth.
    await expect(rows(page)).toHaveCount(5);
    await page.getByTestId("activity-kind").selectOption("answered");
    await expect(rows(page)).toHaveText([r("bob answered a question on ACT-0001 Schema first Left or right? Left.")].map(clock));
    await page.getByTestId("activity-kind").selectOption("");
    await expect(rows(page)).toHaveCount(5);
    const kinds = await rows(page).evaluateAll((all) => all.map((row) => (row as HTMLElement).dataset.kind));
    expect(kinds.filter((kind) => kind !== "question")).toEqual(["answered", "comment", "moved", "created"]);
    await expect(rows(page).and(page.locator('[data-kind="moved"]'))).toHaveText(
      clock(r("agent · claude moved ACT-0001 Schema first from todo to doing the API is ready")),
    );
    await expect(page.getByTestId("activity-day")).toHaveCount(1);
    await expect(page.getByRole("heading", { level: 2, name: "Today" })).toBeVisible();
  });

  test("a row leads to its ticket, question and comment; Back and Esc lead here", async ({ page }) => {
    await page.goto(`${p.base}/ACT/activity`);
    const row = (kind: string) => rows(page).and(page.locator(`[data-kind="${kind}"]`));
    await row("created").getByRole("link").click();
    await expect(page).toHaveURL(r(`${p.base}/ACT/t/ACT-0001`));
    await expect(page.getByTestId("nav-activity")).toHaveAttribute("aria-current", "page");
    await page.keyboard.press("Escape");
    await expect(page).toHaveURL(`${p.base}/ACT/activity`);
    await row("comment").getByRole("link", { name: "Is one enough?" }).click();
    await expect(page).toHaveURL(/tab=comments&focus=c-/);
    await page.goBack();
    await row("answered").getByRole("link", { name: "Left or right?" }).click();
    await expect(page).toHaveURL(/\/ACT\/q\/q-/);
    await page.goBack();
    await expect(rows(page)).toHaveCount(5);
  });

  test("an asset, a deleted ticket; the filters survive a reload", async ({ page }) => {
    const plan = join(p.world, "plan.txt");
    writeFileSync(plan, "one");
    cli(["task", r("ACT-0001"), "asset", "add", plan], bob);
    cli(["task", "new", "Not needed"], bob); // ACT-0002
    cli(["task", r("ACT-0002"), "delete"], bob);
    await page.goto(`${p.base}/ACT/activity`);
    const assets = rows(page).and(page.locator('[data-kind="asset"]'));
    await expect(assets).toHaveText([r("bob added an asset to ACT-0001 Schema first plan.txt")].map(clock));
    // Not `first()`: a burst of writes stamps a ticket's log ahead of the clock.
    await expect(rows(page).filter({ hasText: "Not needed" })).toHaveText(clock(r("bob created ACT-0002 Not needed (deleted)")));
    await shot(page, "page");

    await page.getByTestId("activity-actor").selectOption({ label: "Only agents" });
    await expect(rows(page)).toHaveCount(3);
    await page.getByTestId("activity-kind").selectOption({ label: "Moves" });
    await expect(rows(page)).toHaveCount(1);
    await page.reload();
    await expect(page).toHaveURL(`${p.base}/ACT/activity?kind=moved&actor=agent%3A`);
    await expect(rows(page)).toHaveCount(1);
    await shot(page, "filtered");
    await page.getByTestId("activity-actor").selectOption({ label: "Only me" });
    await expect(page.getByTestId("activity-none")).toContainText("Nothing matches these filters.");
    await shot(page, "nothing");
    // The entry in the sidebar is the whole of it.
    await page.getByTestId("nav-activity").click();
    await expect(rows(page)).toHaveCount(7);
    await page.goBack();
    await expect(page.getByTestId("activity-none")).toBeVisible();
  });

  test("a phone's width", async ({ browser }) => {
    cli(["task", "new", `A long title with a${"b".repeat(70)} in it, as titles of tickets can be`], agent); // ACT-0003
    cli(["task", r("ACT-0003"), "move", "doing", "--reason", `see https://example.com/${"x".repeat(80)}`], agent);
    const context = await browser.newContext({ ...devices["Pixel 7"], viewport: { width: 390, height: 844 }, colorScheme: "light" });
    const page = await context.newPage();
    await page.goto(`${p.base}/ACT/board`);
    await page.getByTestId("nav-menu").tap();
    await page.getByTestId("nav-panel").getByTestId("nav-activity").tap();
    await expect(page.getByTestId("phone-page")).toHaveText("Activity");
    await expect(rows(page)).toHaveCount(9);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)).toBeLessThanOrEqual(0);
    await shot(page, "phone");
    await context.close();
  });

  test("Show more, and Back to a list of the same length", async ({ page }) => {
    for (let n = 0; n < 26; n += 1) {
      for (const status of ["todo", "doing", "todo", "doing"]) cli(["task", r("ACT-0003"), "move", status], agent);
    }
    await page.goto(`${p.base}/ACT/activity?kind=moved`);
    await expect(rows(page)).toHaveCount(100);
    await page.getByTestId("activity-more").click();
    await expect(rows(page)).toHaveCount(106);
    await expect(page.getByTestId("activity-more")).toHaveCount(0);
    await rows(page).filter({ hasText: "Schema first" }).getByRole("link").click();
    await expect(page).toHaveURL(r(`${p.base}/ACT/t/ACT-0001`));
    await page.goBack();
    await expect(rows(page)).toHaveCount(106);
    cli(["task", r("ACT-0003"), "move", "todo"], agent);
    await expect(rows(page)).toHaveCount(107);
  });
});

/** A row's text after its clock time. */
function clock(text: string): RegExp {
  return new RegExp(`^\\s*\\d\\d:\\d\\d\\s+${text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replaceAll(" ", "\\s+")}\\s*$`);
}
