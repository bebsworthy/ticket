// From one ticket to another (TCK-hr1p): the chips of the links panel, the
// references in a text, the palette, the similar rows and a toast, from a
// ticket page that knows where it was opened from (its history entry carries
// the origin) — once opened from the board, once after a reload. Chips are
// links: ⌘/ctrl- and middle-click open a tab. Any error on the page fails.

import { expect, test, type Locator, type Page } from "@playwright/test";
import { nextFrames, settle, useProject } from "./fixture.ts";
import { card, paletteResult } from "./helpers.ts";

test.describe.configure({ mode: "serial" });

test.describe("from ticket to ticket (spawned server, hermetic temp project)", () => {
  const p = useProject("LNK", () => {
    cli(["task", "new", "Parent feature", "--status", "todo"]); // LNK-0001
    cli(["task", "new", "Host of every kind of link", "--status", "doing", "--parent", r("LNK-0001")]); // LNK-0002
    cli(["task", "new", "A child whose title is long enough to be cut off in the sidebar", "--status", "todo", "--parent", r("LNK-0002")]); // LNK-0003
    cli(["task", "new", "A done child", "--status", "done", "--parent", r("LNK-0002")]); // LNK-0004
    cli(["task", "new", "Open blocker", "--status", "todo"]); // LNK-0005
    cli(["task", "new", "Closed blocker", "--status", "done"]); // LNK-0006
    cli(["task", "new", "Related host chore", "--status", "doing"]); // LNK-0007
    cli(["task", "new", "Host of every kind of link, the second", "--status", "idea"]); // LNK-0008: similar
    cli(["task", r("LNK-0002"), "link", "add", "blocked-by", r("LNK-0005")]);
    cli(["task", r("LNK-0002"), "link", "add", "blocked-by", r("LNK-0006")]);
    cli(["task", r("LNK-0002"), "link", "add", "related", r("LNK-0007")]);
    cli(["task", r("LNK-0002"), "desc", "set"], { input: `It builds on ${r("LNK-0007")}.\n` });
  });
  const { cli, r } = p;

  let errors: string[] = [];
  test.beforeEach(({ page }) => {
    errors = [];
    page.on("pageerror", (error) => errors.push(String(error)));
  });
  test.afterEach(() => expect(errors).toEqual([]));

  const chip = (page: Page, testid: string, label: string): Locator =>
    page.getByTestId(testid).and(page.locator(`[data-id="${r(label)}"]`));
  const here = (label: string): string => r(`${p.base}/LNK/t/${label}`);

  async function onTicket(page: Page, label: string): Promise<void> {
    await expect(page).toHaveURL(here(label));
    await expect(page.getByTestId("copy-id")).toHaveText(r(label));
  }

  /** The host's full page, as a person gets there: off the board. */
  async function openHost(page: Page, reload: boolean): Promise<void> {
    await page.goto(`${p.base}/LNK/board`);
    await card(page, r("LNK-0002")).getByTestId("card-open").click();
    await page.getByTestId("peek-full").click();
    await onTicket(page, "LNK-0002");
    if (reload) await page.reload();
    await expect(page.getByTestId("relations-related")).toContainText("Related host chore");
  }

  const CHIPS = [
    ["relations-chip", "LNK-0007"],
    ["relations-parent-chip", "LNK-0001"],
    ["relations-child-chip", "LNK-0003"],
    ["relations-child-chip", "LNK-0004"],
    ["relations-chip", "LNK-0006"],
    ["readiness-blocker", "LNK-0005"],
  ] as const;

  for (const reload of [false, true]) {
    test(`each chip opens its ticket${reload ? ", after a reload" : ""}; Esc and the breadcrumb go back to the board`, async ({
      page,
    }) => {
      for (const [index, [testid, label]] of CHIPS.entries()) {
        await openHost(page, reload);
        await chip(page, testid, label).click();
        await onTicket(page, label);
        if (index % 2 === 0) await page.keyboard.press("Escape");
        else await page.getByTestId("crumb-project").click();
        await expect(page).toHaveURL(`${p.base}/LNK/board`);
      }
      // Back goes one ticket back.
      await openHost(page, reload);
      await chip(page, "relations-chip", "LNK-0007").click();
      await onTicket(page, "LNK-0007");
      await page.goBack();
      await onTicket(page, "LNK-0002");
    });

    test(`so do a reference, the palette, a similar row and a toast${reload ? ", after a reload" : ""}`, async ({ page }) => {
      const ways: Array<[string, (page: Page) => Promise<void>]> = [
        ["LNK-0007", (page) => page.getByTestId("editor-read").locator(`.tref[data-ref="${r("LNK-0007")}"]`).click()],
        [
          "LNK-0006",
          async (page) => {
            await page.keyboard.press("ControlOrMeta+k");
            await page.getByTestId("palette-input").fill("Closed blocker");
            await paletteResult(page, r("LNK-0006")).click();
          },
        ],
        [
          "LNK-0001",
          async (page) => {
            await page.keyboard.press("ControlOrMeta+k");
            await page.getByTestId("palette-input").fill("open parent");
            await page.keyboard.press("Enter");
          },
        ],
        [
          "LNK-0005",
          async (page) => {
            // Started while blocked: the toast offers the blocker.
            await page.getByTestId("header-status").selectOption("todo");
            await settle(page);
            await page.getByTestId("header-status").selectOption("doing");
            await page.getByTestId("toast-open-blocker").click();
          },
        ],
      ];
      for (const [label, way] of ways) {
        await openHost(page, reload);
        await way(page);
        await onTicket(page, label);
        await page.keyboard.press("Escape");
        await expect(page).toHaveURL(`${p.base}/LNK/board`);
      }
      await openHost(page, reload);
      const similar = page.getByTestId("similar-row").first();
      const to = await similar.getAttribute("data-id");
      await similar.click();
      await expect(page.getByTestId("copy-id")).toHaveText(to!);
    });
  }

  test("⌘/ctrl- and middle-click on a chip open a tab, the page stays; a drag does nothing", async ({ page, context }) => {
    await openHost(page, false);
    for (const [testid, label] of CHIPS) {
      for (const how of [{ modifiers: ["ControlOrMeta" as const] }, { button: "middle" as const }]) {
        const [tab] = await Promise.all([context.waitForEvent("page"), chip(page, testid, label).click(how)]);
        await expect(tab).toHaveURL(here(label));
        await tab.close();
      }
    }
    await onTicket(page, "LNK-0002");
    const started = page.evaluate(() => {
      let drags = 0;
      addEventListener("dragstart", () => (drags += 1));
      return new Promise<number>((done) => addEventListener("pointerup", () => setTimeout(() => done(drags), 0)));
    });
    await nextFrames(page);
    const box = (await chip(page, "relations-chip", "LNK-0007").boundingBox())!;
    await page.mouse.move(box.x + 10, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + 60, box.y + 200, { steps: 8 });
    await page.mouse.up();
    expect(await started).toBe(0);
    expect(await page.evaluate(() => getSelection()?.toString())).toBe("");
    await onTicket(page, "LNK-0002");
  });
});
