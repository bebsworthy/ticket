// Leaving with unsaved edits on a phone (TCK-hr1p; the rest: leave.spec.ts):
// from the panel behind the menu button, and from the full-screen drawer.
//
// TICKET_E2E_SHOTS=<dir> also writes screenshots.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { card } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";
async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

test.describe.configure({ mode: "serial" });

test.describe("leaving with unsaved edits, phone", () => {
  const p = useProject("LVP", () => {
    cli(["task", "new", "The edited one", "--status", "todo"]); // LVP-0001
    cli(["task", "new", "Related chore", "--status", "todo"]); // LVP-0002
    cli(["task", r("LVP-0001"), "link", "add", "related", r("LVP-0002")]);
  });
  const { cli, r } = p;

  let errors: string[] = [];
  test.beforeEach(async ({ page }) => {
    errors = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    await page.addInitScript(() => {
      window.confirm = () => false;
    });
  });
  test.afterEach(() => expect(errors).toEqual([]));

  const source = (page: Page) => page.getByTestId("editor-source");
  async function edit(page: Page): Promise<void> {
    await page.getByTestId("editor-edit").tap();
    await source(page).fill("unsaved on purpose\n");
    await source(page).blur();
  }
  async function answer(page: Page, how: "stay" | "leave"): Promise<void> {
    await page.getByTestId(`leave-${how}`).tap();
    await expect(page.getByTestId("leave-dialog")).toHaveCount(0);
  }

  test("a chip, and the panel: the question is over it, and a tap answers it", async ({ page }) => {
    await page.goto(r(`${p.base}/LVP/t/LVP-0001`));
    await edit(page);
    const chip = page.getByTestId("relations-chip");
    expect((await chip.boundingBox())!.height).toBeGreaterThanOrEqual(36);
    await chip.tap();
    await expect(page.getByTestId("leave-question")).toContainText("unsaved edits");
    await shot(page, "dialog-phone");
    await answer(page, "stay");
    await expect(source(page)).toHaveValue("unsaved on purpose\n");

    await page.getByTestId("nav-menu").tap();
    await page.getByTestId("nav-streams").tap();
    await expect(page.getByTestId("leave-dialog")).toBeVisible();
    await shot(page, "dialog-phone-panel");
    await answer(page, "stay");
    await expect(page).toHaveURL(r(`${p.base}/LVP/t/LVP-0001`));
    await expect(page.getByTestId("nav-streams")).toBeVisible(); // the panel is still there
    await page.getByTestId("nav-streams").tap();
    await answer(page, "leave");
    await expect(page).toHaveURL(`${p.base}/LVP/streams`);
    await expect(page.getByTestId("nav-panel")).toHaveCount(0);
    // The page takes taps again.
    await page.getByTestId("nav-menu").tap();
    await expect(page.getByTestId("nav-panel")).toBeVisible();
  });

  test("the drawer", async ({ page }) => {
    await page.goto(`${p.base}/LVP/board`);
    await card(page, r("LVP-0001")).getByTestId("card-open").tap();
    await expect(page.getByTestId("peek")).toBeVisible();
    await page.getByTestId("editor-source").or(page.getByTestId("editor-edit")).first().waitFor();
    if (await page.getByTestId("editor-edit").count()) await edit(page); // else the draft of the test before
    await page.getByTestId("peek-close").tap();
    await expect(page.getByTestId("leave-dialog")).toBeVisible();
    await shot(page, "dialog-phone-drawer");
    await answer(page, "stay");
    await expect(page.getByTestId("peek")).toBeVisible();
    await page.getByTestId("peek-close").tap();
    await answer(page, "leave");
    await expect(page.getByTestId("peek")).toHaveCount(0);
  });
});
