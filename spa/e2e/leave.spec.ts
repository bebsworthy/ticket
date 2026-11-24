// Leaving with unsaved edits (TCK-hr1p): the app's own question, from every
// way out of a ticket page and of the drawer, in a browser that answers
// `window.confirm` with no by itself. The questions' words: editor.spec.ts
// and assets.spec.ts; the phone: leave.mobile.spec.ts.
//
// TICKET_E2E_SHOTS=<dir> also writes screenshots.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { answerLeave, card, paletteResult } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

const TICKET = "This ticket has unsaved edits — leave? (kept as a draft)";

test.describe.configure({ mode: "serial" });

test.describe("leaving with unsaved edits (spawned server, hermetic temp project)", () => {
  const p = useProject("LVE", () => {
    cli(["task", "new", "The edited one", "--status", "todo"]); // LVE-0001
    cli(["task", "new", "Related chore", "--status", "idea"]); // LVE-0002, left of the drawer
    cli(["task", r("LVE-0001"), "link", "add", "related", r("LVE-0002")]);
  });
  const { cli, r } = p;

  let errors: string[] = [];
  let dialogs: string[] = [];
  test.beforeEach(async ({ page }) => {
    errors = [];
    dialogs = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    page.on("dialog", (dialog) => {
      dialogs.push(dialog.type());
      void dialog.accept();
    });
    await page.addInitScript(() => {
      window.confirm = () => false;
    });
  });
  test.afterEach(() => {
    expect(errors).toEqual([]);
    // A reload's own prompt is the browser's, nothing else is.
    expect(dialogs.filter((type) => type !== "beforeunload")).toEqual([]);
  });

  const here = (label: string): string => r(`${p.base}/LVE/t/${label}`);
  const source = (page: Page) => page.getByTestId("editor-source");
  const dialog = (page: Page) => page.getByTestId("leave-dialog");

  /** The ticket's page, reached from the board, with an unsaved draft. */
  async function dirtyPage(page: Page): Promise<void> {
    await page.goto(`${p.base}/LVE/board`);
    await page.evaluate(() => localStorage.clear()); // a kept draft would ask in the drawer
    await card(page, r("LVE-0001")).getByTestId("card-open").click();
    await page.getByTestId("peek-full").click();
    await expect(page).toHaveURL(here("LVE-0001"));
    await edit(page);
  }
  async function edit(page: Page): Promise<void> {
    // A draft kept from before opens the editor by itself.
    await source(page).or(page.getByTestId("editor-edit")).waitFor();
    if ((await source(page).count()) === 0) await page.getByTestId("editor-edit").click();
    await source(page).fill("unsaved on purpose\n");
    await source(page).blur();
  }
  /** The board's drawer on the ticket, with an unsaved draft. */
  async function dirtyDrawer(page: Page): Promise<void> {
    await page.goto(`${p.base}/LVE/board`);
    await card(page, r("LVE-0001")).getByTestId("card-open").click();
    await expect(page.getByTestId("peek").getByTestId("copy-id")).toHaveText(r("LVE-0001"));
    await edit(page);
  }
  async function draftIsKept(page: Page): Promise<void> {
    await page.goto(here("LVE-0001"));
    await expect(source(page)).toHaveValue("unsaved on purpose\n");
  }

  test("a chip: Stay keeps the page and the focus, Leave opens the ticket and keeps the draft", async ({ page }) => {
    await dirtyPage(page);
    const chip = page.getByTestId("relations-chip");
    await chip.click();
    await expect(dialog(page)).toBeVisible();
    await expect(page.getByTestId("leave-question")).toHaveText(TICKET);
    await expect(page.getByTestId("leave-stay")).toBeFocused();
    await shot(page, "dialog-desktop");
    await page.keyboard.press("Enter");
    await expect(dialog(page)).toHaveCount(0);
    await expect(page).toHaveURL(here("LVE-0001"));
    await expect(source(page)).toHaveValue("unsaved on purpose\n");
    await expect(chip).toBeFocused();

    // Enter on the chip asks; the Enter that asked does not answer.
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("leave-stay")).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("leave-leave")).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(page.getByTestId("leave-stay")).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(here("LVE-0002"));
    await expect(page.getByTestId("copy-id")).toHaveText(r("LVE-0002"));
    // Nothing of the dialog's is left on the page.
    await expect.poll(() => page.evaluate(() => document.body.style.cssText)).not.toMatch(/overflow|pointer-events/);
    // The new page is clean and knows where it came from.
    await page.keyboard.press("Escape");
    await expect(page).toHaveURL(`${p.base}/LVE/board`);
    await draftIsKept(page);
  });

  test("a draft a reload restored can be left", async ({ page }) => {
    await dirtyPage(page);
    await page.reload();
    await expect(source(page)).toHaveValue("unsaved on purpose\n");
    await page.getByTestId("relations-chip").click();
    await answerLeave(page, "leave", TICKET);
    await expect(page).toHaveURL(here("LVE-0002"));
    await draftIsKept(page);
  });

  test("the sidebar, the project menu, the breadcrumb, the palette and Esc ask too", async ({ page }) => {
    const palette = async (): Promise<void> => {
      await page.keyboard.press("ControlOrMeta+k");
      await page.getByTestId("palette-input").fill("Related chore");
      await expect(paletteResult(page, r("LVE-0002"))).toBeVisible();
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("ArrowUp");
      await page.keyboard.press("Enter");
    };
    const ways: Array<[string, () => Promise<void>, string]> = [
      ["the sidebar", () => page.getByTestId("nav-streams").click(), `${p.base}/LVE/streams`],
      ["the breadcrumb", () => page.getByTestId("crumb-project").click(), `${p.base}/LVE/board`],
      ["the palette", palette, here("LVE-0002")],
      ["Esc", () => page.keyboard.press("Escape"), `${p.base}/LVE/board`],
      [
        "the project menu",
        async () => {
          await page.getByTestId("project-switcher").click();
          await page.getByTestId("project-item-all").click();
        },
        `${p.base}/q`,
      ],
    ];
    for (const [name, go, to] of ways) {
      await test.step(name, async () => {
        await dirtyPage(page);
        await go();
        await expect(page.getByTestId("leave-stay")).toBeFocused();
        await page.keyboard.press("Escape");
        await expect(dialog(page)).toHaveCount(0);
        await expect(page).toHaveURL(here("LVE-0001"));
        await expect(source(page)).toHaveValue("unsaved on purpose\n");
        await go();
        await answerLeave(page, "leave", TICKET);
        await expect(page).toHaveURL(to);
        await expect(page.getByTestId("palette-overlay")).toHaveCount(0);
      });
    }
    await draftIsKept(page);
  });

  test("another pane, and a new ticket: each happens on Leave only", async ({ page }) => {
    await dirtyPage(page);
    await page.getByTestId("tab-spec").click();
    await answerLeave(page, "stay", "The desc pane has unsaved changes — leave it? (kept as a draft)");
    await expect(source(page)).toHaveAttribute("data-tab", "desc");
    await page.getByTestId("tab-spec").click();
    await answerLeave(page, "leave");
    await expect(source(page)).toHaveAttribute("data-tab", "spec");
    await expect(page.getByTestId("tab-spec")).toBeFocused();

    await page.getByTestId("nav-new-ticket").click();
    await answerLeave(page, "stay", TICKET);
    await expect(page).toHaveURL(here("LVE-0001"));
    await page.getByTestId("nav-new-ticket").click();
    await answerLeave(page, "leave", TICKET);
    await expect(page.getByTestId("composer-title")).toBeVisible();
    await page.keyboard.press("Escape");
    // Refused before, it opens nothing later.
    await expect(page.getByTestId("composer-title")).toHaveCount(0);
  });

  test("the page's keys are off while it asks, and Back takes the question along", async ({ page }) => {
    await dirtyPage(page);
    await page.getByTestId("relations-chip").click();
    await expect(page.getByTestId("leave-stay")).toBeFocused();
    for (const key of ["e", "?", "[", "ControlOrMeta+k"]) await page.keyboard.press(key);
    await expect(page.getByTestId("palette-overlay")).toHaveCount(0);
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByTestId("nav-fold")).toHaveAttribute("aria-expanded", "true");
    // A press beside it is no answer.
    await page.mouse.click(20, 300);
    await expect(dialog(page)).toBeVisible();
    await page.goBack();
    await expect(page.getByTestId("board")).toBeVisible();
    await expect(dialog(page)).toHaveCount(0);
    // That entry's drawer has the kept draft: it asks anew, for its own move.
    await expect(page.getByTestId("peek").getByTestId("copy-id")).toHaveText(r("LVE-0001"));
    await expect(source(page)).toHaveValue("unsaved on purpose\n");
    await page.getByTestId("nav-streams").click();
    await answerLeave(page, "leave", TICKET);
    await expect(page).toHaveURL(`${p.base}/LVE/streams`);
  });

  test("the drawer: a swap, its close button and Esc ask; Esc in the question leaves the drawer open", async ({
    page,
  }) => {
    const peekId = page.getByTestId("peek").getByTestId("copy-id");
    const ways: Array<[string, () => Promise<void>, "swap" | "close"]> = [
      ["a card", () => card(page, r("LVE-0002")).getByTestId("card-open").click(), "swap"],
      ["✕", () => page.getByTestId("peek-close").click(), "close"],
      ["Esc", () => page.keyboard.press("Escape"), "close"],
    ];
    for (const [name, move, kind] of ways) {
      await test.step(name, async () => {
        await dirtyDrawer(page);
        await move();
        await expect(page.getByTestId("leave-stay")).toBeFocused();
        await expect(page.getByTestId("leave-question")).toHaveText(TICKET);
        if (kind === "swap") await shot(page, "dialog-drawer");
        // Over the drawer: the press lands on the dialog, not on it.
        const box = (await page.getByTestId("peek").boundingBox())!;
        expect(
          await page.evaluate(
            ([x, y]) => document.elementFromPoint(x!, y!)?.closest('[data-testid="leave-dialog"]') !== null,
            [box.x + box.width / 2, box.y + 100],
          ),
        ).toBe(true);
        for (const key of ["j", "k"]) await page.keyboard.press(key);
        await page.keyboard.press("Escape");
        await expect(dialog(page)).toHaveCount(0);
        await expect(peekId).toHaveText(r("LVE-0001"));
        await expect(page).toHaveURL(r(`${p.base}/LVE/board?peek=LVE-0001`));
        await expect(source(page)).toHaveValue("unsaved on purpose\n");
        await move();
        await answerLeave(page, "leave", TICKET);
        if (kind === "swap") {
          await expect(peekId).toHaveText(r("LVE-0002"));
          await expect(page).toHaveURL(r(`${p.base}/LVE/board?peek=LVE-0002`));
        } else {
          await expect(page.getByTestId("peek")).toHaveCount(0);
          await expect(page).toHaveURL(`${p.base}/LVE/board`);
        }
      });
    }
    // The cursor takes the drawer along: asked once, swapped on Leave.
    await dirtyDrawer(page);
    await page.keyboard.press("h");
    await expect(peekId).toHaveText(r("LVE-0001"));
    await answerLeave(page, "leave", TICKET);
    await expect(peekId).toHaveText(r("LVE-0002"));
    await expect(dialog(page)).toHaveCount(0);
    // Back closes the drawer unasked, as documented.
    await dirtyDrawer(page);
    await page.goBack();
    await expect(page.getByTestId("peek")).toHaveCount(0);
    await expect(dialog(page)).toHaveCount(0);
    await draftIsKept(page);
  });

  test("a chip in the drawer, and Open full page", async ({ page }) => {
    await dirtyDrawer(page);
    await page.getByTestId("peek").getByTestId("relations-chip").click();
    await answerLeave(page, "leave", TICKET);
    await expect(page).toHaveURL(here("LVE-0002"));
    await dirtyDrawer(page);
    await page.getByTestId("peek-full").click();
    await answerLeave(page, "leave", TICKET);
    await expect(page).toHaveURL(here("LVE-0001"));
    await expect(source(page)).toHaveValue("unsaved on purpose\n");
  });
});
