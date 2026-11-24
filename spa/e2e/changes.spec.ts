// "Since your last visit" (TCK-sscm) — MUTATING, so it runs against a SPAWNED
// `ticket serve` on a HERMETIC temp project (`useProject`). The server writes
// as Ada; the CLI calls are another's.
//
// Covers: the first visit, live rows and count, what the reader did stays
// out, only "Mark as seen" moves the mark (not a look, a reload or another
// tab), a list that changed under the click, the panel kept over a visit to
// a ticket, every ticket view, a phone's width. Set TICKET_E2E_SHOTS=<dir>
// to also save review screenshots.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { devices, expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { card } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";

test.describe.configure({ mode: "serial" });

async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

test.describe("changes panel (spawned server, hermetic project)", () => {
  const p = useProject(
    "CHG",
    () => {
      cli(["task", "new", "Schema first", "--status", "todo"]); // CHG-0001
      cli(["task", "new", "Old name", "--status", "todo"]); // CHG-0002
      cli(["task", "new", "Which way to go", "--status", "todo"]); // CHG-0003
      cli(["task", "new", "Not needed", "--status", "backlog"]); // CHG-0004
      cli(["task", r("CHG-0003"), "desc", "set"], { input: "One line.\n" });
    },
    { env: { TICKET_ACTOR: "Ada" } },
  );
  const { cli, r } = p;
  const agent = { env: { TICKET_ACTOR: "agent:claude for Ada" } };
  const bob = { env: { TICKET_ACTOR: "bob" } };

  const toggle = (page: Page) => page.getByTestId("changes-toggle");
  const count = (page: Page) => page.getByTestId("changes-count");
  const rows = (page: Page, group: string) =>
    page.getByTestId("changes-group").and(page.locator(`[data-group="${group}"]`)).getByTestId("changes-row");

  test("the first visit has nothing; what others do shows up live", async ({ page }) => {
    await page.goto(`${p.base}/CHG`);
    await expect(card(page, r("CHG-0001"))).toBeVisible();
    await expect(toggle(page)).toHaveText("Changes");
    await expect(count(page)).toHaveCount(0);
    await toggle(page).click();
    await expect(page.getByTestId("changes-none")).toHaveText("Nothing has changed.");
    await shot(page, "empty-light");

    cli(["task", r("CHG-0001"), "move", "doing", "--reason", "the API is ready"], agent);
    await expect(rows(page, "moved")).toContainText(["todo → doing"]);
    await expect(rows(page, "moved")).toContainText(["the API is ready"]);
    await expect(rows(page, "moved")).toContainText(["agent · claude"]);
    cli(["task", r("CHG-0001"), "move", "done", "--reason", "shipped"], agent);
    await expect(rows(page, "closed")).toContainText(["todo → doing → done"]);
    cli(["task", r("CHG-0002"), "update"], { ...bob, input: JSON.stringify({ title: "New name" }) });
    await expect(rows(page, "retitled")).toContainText(["was: Old name"]);
    cli(["task", r("CHG-0004"), "delete"], bob);
    await expect(rows(page, "deleted")).toContainText(["Not needed"]);
    cli(["task", r("CHG-0003"), "question", "add"], { ...agent, input: JSON.stringify({ question: "Left or right?" }) });
    await expect(rows(page, "questions")).toContainText(["Left or right?"]);
    cli(["task", r("CHG-0003"), "comment", "add", "--target", "desc", "--from", "L1-C1", "--to", "L1-C3"], {
      ...bob,
      input: "Is one enough?",
    });
    await expect(rows(page, "comments")).toContainText(["Is one enough?"]);
    cli(["task", "new", "Found on the way"], agent); // CHG-0005
    await expect(rows(page, "created")).toContainText(["Found on the way"]);
    await expect(count(page)).toHaveText("6");
    await shot(page, "panel-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "panel-dark");
  });

  test("the reader's own changes are counted, not listed", async ({ page }) => {
    await page.goto(`${p.base}/CHG`);
    await page.keyboard.press("c");
    await page.getByTestId("composer-title").fill("My own idea");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("ticket-card").filter({ hasText: "My own idea" })).toBeVisible();
    await page.keyboard.press("Escape");
    await toggle(page).click();
    await expect(page.getByTestId("changes-own")).toContainText("1 change of your own");
    await expect(rows(page, "created")).toHaveCount(1);
    await expect(count(page)).toHaveText("6");
  });

  test("looking, reloading and a second tab mark nothing; every ticket view has it", async ({ page, context }) => {
    for (const view of ["board", "list", "timeline", "streams"]) {
      await page.goto(`${p.base}/CHG/${view}`);
      await toggle(page).click();
      await expect(rows(page, "created")).toHaveCount(1);
      await shot(page, `${view}-light`);
    }
    await page.reload();
    await expect(count(page)).toHaveText("6");
    const other = await context.newPage();
    await other.goto(`${p.base}/CHG`);
    await expect(count(other)).toHaveText("6");
    await other.close();
    await page.reload();
    await expect(count(page)).toHaveText("6");
  });

  test("a row opens its ticket or question; Back finds the panel open", async ({ page }) => {
    await page.goto(`${p.base}/CHG`);
    await toggle(page).click();
    await rows(page, "closed").getByRole("link").click();
    await expect(page).toHaveURL(r(`${p.base}/CHG/t/CHG-0001`));
    await page.goBack();
    await expect(page.getByTestId("changes-panel")).toBeVisible();
    await rows(page, "questions").getByRole("link").click();
    await expect(page).toHaveURL(/\/CHG\/q\/q-/);
    await page.goBack();
    await rows(page, "comments").getByRole("link").click();
    await expect(page).toHaveURL(/tab=comments&focus=c-/);
  });

  test("a list that changed under the click is shown again, not marked", async ({ page }) => {
    await page.goto(`${p.base}/CHG`);
    await toggle(page).click();
    await expect(rows(page, "created")).toHaveCount(1);
    // The write lands while the click's request is on its way.
    await page.route(
      "**/changes/seen",
      async (route) => {
        cli(["task", "new", "Just now"], bob);
        await route.continue();
      },
      { times: 1 },
    );
    await page.getByTestId("changes-seen").click();
    await expect(page.getByTestId("changes-problem")).toContainText("Something changed");
    await expect(rows(page, "created")).toContainText(["Just now", "Found on the way"]);
    await expect(count(page)).toHaveText("7");
  });

  test("a phone's width", async ({ browser }) => {
    const context = await browser.newContext({ ...devices["Pixel 7"], colorScheme: "light" });
    const page = await context.newPage();
    await page.goto(`${p.base}/CHG`);
    await toggle(page).click();
    await expect(rows(page, "created")).toHaveCount(2);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    expect(overflow).toBeLessThanOrEqual(0);
    await shot(page, "phone-light");
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "phone-dark");
    await page.goto(`${p.base}/CHG/timeline`);
    await expect(count(page)).toHaveText("7");
    await shot(page, "phone-timeline-dark");
    await context.close();
  });

  test("Mark as seen clears it here and in the other tab", async ({ page, context }) => {
    await page.goto(`${p.base}/CHG`);
    const other = await context.newPage();
    await other.goto(`${p.base}/CHG`);
    await expect(count(other)).toHaveText("7");
    await toggle(page).click();
    await page.getByTestId("changes-seen").click();
    await expect(page.getByTestId("changes-panel")).toHaveCount(0);
    await expect(count(page)).toHaveCount(0);
    await expect(toggle(page)).toBeFocused();
    await expect(count(other)).toHaveCount(0);
    // The next change starts the next list.
    cli(["task", r("CHG-0002"), "move", "doing"], agent);
    await expect(count(page)).toHaveText("1");
    await expect(count(other)).toHaveText("1");
  });
});
