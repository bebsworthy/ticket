// Palette e2e (TCK-0055) — the ⌘K palette as an ACTOR, against a SPAWNED
// `ticket serve` on a HERMETIC temp project seeded via the CLI (the
// shared `useProject` fixture, e2e/fixture.ts). READ-ONLY on the fixture: every command exercised here
// changes only view state (URL params, localStorage) or reads data —
// nothing mutates tickets.
//
// Covers: ⌘K and ctrl+k open, "clear filters" applied to a seeded
// ?theme= URL (param stripped, select reset), "Keyboard shortcuts" →
// the help sheet, and the full-text
// jump fallback: a word seeded ONLY in a ticket body (CLI `desc set`)
// jumps to the ticket, labelled "body match". TCK-0095: the server's
// real `«…»`-marked snippet renders its hit as <mark>, no raw markers.
// TCK-0094: id-shaped queries resolve the CLOSED PAL-0004 as the first
// row and Enter jumps; an unknown id shows no row; TCK-0128: the ids are
// hash ids, so the queries are the real id in either case (`PAL-K3V9`,
// `pal-k3v9` → canonical `PAL-k3v9`) — the legacy number forms (`pal-4`,
// a bare `4`) need a migrated (`was:`-aliased) ticket and are covered by the shell spec's
// alias test instead;
// and Enter pressed right after typing acts on the NEW query, never the
// previous query's still-listed rows.

import { expect, test } from "@playwright/test";
import { useProject } from "./fixture.ts";

// Lives only in PAL-0003's DESCRIPTION — no title contains it, so the
// title-scope search misses and the body fallback must carry the jump.
const BODY_WORD = "xyloframe";

test.describe.configure({ mode: "serial" });

test.describe("palette (spawned server, hermetic temp project)", () => {
  const p = useProject("PAL", () => {
    cli(["task", "new", "Palette foundation", "--status", "todo", "--theme", "web-ui", "--release", "3"]); // PAL-0001
    cli(["task", "new", "Smurf herder", "--status", "idea"]); // PAL-0002
    cli(["task", "new", "Body word carrier", "--status", "todo"]); // PAL-0003
    cli(["task", "new", "Closed carrier", "--status", "done"]); // PAL-0004 (TCK-0094)
    cli(["task", r("PAL-0003"), "desc", "set"], {
      input: `A seeded description.\n\nThe word ${BODY_WORD} appears nowhere in any title.\n`,
    });
  });
  const { cli, ids, r } = p;

  async function openPalette(page: import("@playwright/test").Page, key = "Control+k"): Promise<void> {
    await page.keyboard.press(key);
    await expect(page.getByTestId("command-palette")).toBeVisible();
    await expect(page.getByTestId("palette-input")).toBeFocused();
  }

  test("⌘K opens the palette; ctrl+k does too", async ({ page }) => {
    await page.goto(`${p.base}/PAL`);
    await expect(page.locator(r('[data-id="PAL-0001"]'))).toBeVisible();
    await openPalette(page, "Meta+k");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("command-palette")).toHaveCount(0);
    await openPalette(page, "Control+k");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("command-palette")).toHaveCount(0);
  });

  test("clear filters: a seeded ?theme= URL loses the param and the select resets", async ({ page }) => {
    await page.goto(`${p.base}/PAL?theme=web-ui`);
    await expect(page.locator(r('[data-id="PAL-0001"]'))).toBeVisible(); // the themed card
    await expect(page.locator(r('[data-id="PAL-0002"]'))).toHaveCount(0); // filtered away
    await openPalette(page);
    await page.getByTestId("palette-input").fill("clear");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/\/PAL\/board$/);
    await expect(page.getByTestId("filter-theme")).toHaveValue("");
    await expect(page.locator(r('[data-id="PAL-0002"]'))).toBeVisible();
  });

  test("Keyboard shortcuts: the palette opens the help sheet", async ({ page }) => {
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill("shortcuts");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("shortcut-help")).toBeVisible();
    await page.keyboard.press("Escape"); // close the sheet (state-neutral)
    await expect(page.getByTestId("shortcut-help")).toHaveCount(0);
  });

  test("snippet hits render as <mark>, never raw «» markers (TCK-0095)", async ({ page }) => {
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill("foundation");
    const row = page.locator(r('[data-testid="palette-result"][data-id="PAL-0001"]'));
    await expect(row).toBeVisible();
    await expect(row.locator("mark")).toHaveText("foundation");
    await expect(row).toContainText("Palette foundation");
    await expect(row).not.toContainText("«");
    await expect(row).not.toContainText("»");
  });

  for (const variant of ["upper-case", "lower-case"]) {
    test(`id jump: the ${variant} id resolves the closed PAL-0004 first; Enter jumps (TCK-0094)`, async ({ page }) => {
      const id = ids.id("PAL-0004");
      const query = variant === "upper-case" ? id.toUpperCase() : id.toLowerCase();
      await page.goto(`${p.base}/PAL`);
      await openPalette(page);
      await page.getByTestId("palette-input").fill(query);
      const row = page.locator('[data-testid="palette-result"][data-match="id"]');
      await expect(row).toHaveAttribute("data-id", r("PAL-0004"));
      await expect(row).toContainText("Closed carrier");
      await expect(row.getByTestId("status-badge")).toHaveText("done");
      await expect(page.locator('[data-testid="palette-list"] [role="option"]').first()).toHaveAttribute(
        "aria-selected",
        "true",
      );
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(new RegExp(`\\/PAL\\/t\\/${ids.id("PAL-0004")}$`));
      await expect(page.getByTestId("detail-title")).toHaveText("Closed carrier");
    });
  }

  test("Enter right after typing acts on the new query, not the stale rows (TCK-0094)", async ({ page }) => {
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    const input = page.getByTestId("palette-input");
    await input.fill("foundation");
    await expect(page.locator(r('[data-testid="palette-result"][data-id="PAL-0001"]'))).toBeVisible();
    await input.fill(ids.id("PAL-0004").toLowerCase());
    await page.keyboard.press("Enter"); // inside the debounce — PAL-0001 is still listed
    await expect(page).toHaveURL(new RegExp(`\\/PAL\\/t\\/${ids.id("PAL-0004")}$`));
    await expect(page.getByTestId("detail-title")).toHaveText("Closed carrier");
  });

  test("id jump: an unknown id yields no row and no error (TCK-0094)", async ({ page }) => {
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    const probe = page.waitForResponse((response) => response.url().endsWith(r("/api/projects/PAL/tasks/PAL-0099")));
    await page.getByTestId("palette-input").fill(r("PAL-0099"));
    expect((await probe).status()).toBe(404); // the exact-id probe ran and missed
    await expect(page.getByTestId("palette-empty")).toHaveText("No tickets match");
    await expect(page.locator('[data-match="id"]')).toHaveCount(0);
  });

  test("body fallback: a body-only word jumps to the ticket, labelled body match", async ({ page }) => {
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill(BODY_WORD);
    const row = page.locator(r('[data-testid="palette-result"][data-id="PAL-0003"]'));
    await expect(row).toBeVisible();
    await expect(row).toContainText("body match");
    await page.keyboard.press("Enter"); // the row holds the active cursor
    await expect(page).toHaveURL(new RegExp(`\\/PAL\\/t\\/${ids.id("PAL-0003")}$`));
    await expect(page.getByTestId("detail-title")).toHaveText("Body word carrier");
  });
});
