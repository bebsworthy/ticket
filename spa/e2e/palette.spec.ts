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
// TCK-0094, TCK-9hkw: ids, whole and partial, of tickets and questions, of
// this project and of a second one (OTH), typed and pasted; an unknown id
// shows no row. The legacy numbers need a migrated (`was:`-aliased) ticket:
// `server::lookup` and the shell spec's alias test have them;
// TCK-1qaa: a phrase's section, live (no model here) and with the engine's
// routes mocked;
// and Enter pressed right after typing acts on the NEW query, never the
// previous query's still-listed rows.

import { expect, test } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { useProject } from "./fixture.ts";
import { paletteResult } from "./helpers.ts";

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
    cli(["task", r("PAL-0003"), "question", "add"], { input: "# Which frame is the right one?\n" }); // q-000001
    cli(["task", r("PAL-0003"), "question", "answer", r("q-000001"), "--text", "this one"]);
    cli(["task", r("PAL-0003"), "question", "resolve", r("q-000001")]);
    const oth = join(p.world, "other");
    mkdirSync(oth);
    p.cliRaw(["init", "OTH"], { cwd: oth });
    other = p.cliRaw(["task", "new", "Ticket elsewhere"], { cwd: oth }).split("\n")[0]!.trim();
  });
  let other = "";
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
    const asked = page.waitForResponse((response) => response.url().includes("/api/lookup?"));
    await page.getByTestId("palette-input").fill("PAL-zzzzzzzz");
    expect((await (await asked).json()).data).toEqual({ rows: [], skipped: [] });
    await expect(page.getByTestId("palette-empty")).toHaveText("No tickets match");
    await expect(page.locator('[data-match="id"]')).toHaveCount(0);
  });

  test("partial ids, with and without the code, list the ticket (TCK-9hkw)", async ({ page }) => {
    const id = ids.id("PAL-0004");
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    const input = page.getByTestId("palette-input");
    await input.fill(id.slice(0, -1));
    await expect(paletteResult(page, id)).toBeVisible();
    // Bare: after the text results (none here), under its heading.
    await input.fill(id.slice("PAL-".length, -1));
    await expect(page.locator('[data-section="words"]').locator(`[data-id="${id}"]`)).toBeVisible();
    await expect(page.locator('[data-section="words"]')).toContainText("By id");
    // Bare and whole: first.
    await input.fill(id.slice("PAL-".length));
    await expect(page.locator('[data-section="ids"]').locator(`[data-id="${id}"]`)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("detail-title")).toHaveText("Closed carrier");
  });

  test("a resolved question, whole or partial, opens on its page (TCK-9hkw)", async ({ page }) => {
    const qid = r("q-000001");
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    const input = page.getByTestId("palette-input");
    await input.fill(qid.slice("q-".length)); // whole, without the `q-`
    await expect(paletteResult(page, qid)).toContainText("resolved question");
    await input.fill(qid.slice(0, 5));
    await expect(paletteResult(page, qid)).toContainText("Which frame is the right one?");
    await paletteResult(page, qid).click();
    await expect(page).toHaveURL(new RegExp(`/PAL/q/${qid}$`));
    await expect(page.getByText("Which frame is the right one?").first()).toBeVisible();
  });

  test("another project's id, from a project and from /q (TCK-9hkw)", async ({ page }) => {
    for (const from of ["/PAL", "/q"]) {
      await page.goto(`${p.base}${from}`);
      await openPalette(page);
      await page.getByTestId("palette-input").fill(other);
      await expect(paletteResult(page, other)).toContainText("Ticket elsewhere");
      await expect(paletteResult(page, other).locator(".project")).toHaveText("OTH");
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(new RegExp(`/OTH/t/${other}$`));
      await expect(page.getByTestId("detail-title")).toHaveText("Ticket elsewhere");
    }
  });

  test("pasted: several lines with noise list one row each; a URL works (TCK-9hkw)", async ({ page, context }) => {
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    const input = page.getByTestId("palette-input");
    const paste = async (text: string): Promise<void> => {
      await input.fill("");
      await page.evaluate((value) => navigator.clipboard.writeText(value), text);
      await page.keyboard.press("ControlOrMeta+v");
    };
    await paste(`- \`${ids.id("PAL-0004")}\`,\n- [${other}].\n- "${ids.id("PAL-0001")}"`);
    const rows = page.locator('[data-section="ids"] [data-testid="palette-result"]');
    await expect(rows).toHaveCount(3);
    for (const [n, id] of [ids.id("PAL-0004"), other, ids.id("PAL-0001")].entries()) {
      await expect(rows.nth(n)).toHaveAttribute("data-id", id);
    }
    await paste(`${p.base}/PAL/t/${ids.id("PAL-0002")}?tab=spec`);
    await expect(rows).toHaveCount(1);
    await expect(rows).toHaveAttribute("data-id", ids.id("PAL-0002"));
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("detail-title")).toHaveText("Smurf herder");
  });

  test("on a phone, rows stay inside the palette (TCK-9hkw)", async ({ page }) => {
    await page.setViewportSize({ width: 375, height: 700 });
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill(`${other} ${r("q-000001")} ${ids.id("PAL-0004")}`);
    await expect(page.locator('[data-section="ids"] [data-testid="palette-result"]')).toHaveCount(3);
    const overflow = await page.getByTestId("palette-list").evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow).toBe(0);
    const box = (await page.getByTestId("command-palette").boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(375);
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

  test("a phrase lists what matches any of its words, says why, and opens a row (TCK-1qaa)", async ({ page }) => {
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill(`where is the ${BODY_WORD}`);
    const section = page.locator('[data-section="meaning"]');
    await expect(section).toContainText("Matching words");
    const row = section.locator(r('[data-id="PAL-0003"]'));
    await expect(row).toContainText("Body word carrier");
    await expect(page.getByTestId("similarity-notice")).toContainText("Matching words only");
    // Listed by its text, it is not listed again.
    await page.getByTestId("palette-input").fill("Smurf herder");
    await expect(paletteResult(page, ids.id("PAL-0002"))).toHaveCount(1);
    await expect(page.getByTestId("similarity-notice")).toBeVisible();
    await expect(section).toHaveCount(0);
    await page.getByTestId("palette-input").fill(`where is the ${BODY_WORD}`);
    await row.click();
    await expect(page.getByTestId("detail-title")).toHaveText("Body word carrier");
  });

  test("the enable button, its progress, and the rows by meaning (mocked engine, TCK-1qaa)", async ({ page }) => {
    let state: "missing" | "downloading" | "ready" = "missing";
    let posts = 0;
    const json = (data: unknown) => ({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ ok: true, data }),
    });
    await page.route("**/api/projects/PAL/similar?*", (route) => {
      const row = { id: ids.id("PAL-0004"), title: "Closed carrier", status: "done" };
      const ready = state === "ready";
      return route.fulfill(
        json({ engine: ready ? "embeddings" : "fts", reason: ready ? null : "model_missing", rows: [row], shown: 1, total: 1 }),
      );
    });
    await page.route("**/api/projects/PAL/index", (route) => {
      if (route.request().method() === "POST") {
        posts += 1;
        state = "downloading";
      }
      const running = state === "downloading";
      const answer = json({
        available: true,
        automatic: true,
        model: { name: "m", size: 23_685_172, present: state === "ready" },
        tickets: { live: 4, stale: state === "ready" ? 0 : 4 },
        job: { state: running ? "downloading" : "idle", done: running ? 12 : 0, total: running ? 24 : 0, error: null },
      });
      if (running && route.request().method() === "GET") state = "ready";
      return route.fulfill(answer);
    });
    await page.goto(`${p.base}/PAL`);
    await openPalette(page);
    await page.getByTestId("palette-input").fill("things that are shut");
    const section = page.locator('[data-section="meaning"]');
    await expect(section).toContainText("Matching words");
    await expect(page.getByTestId("similarity-enable")).toHaveText("Enable similarity (24 MB download)");
    expect(posts).toBe(0);
    await page.getByTestId("similarity-enable").click();
    await expect(page.getByTestId("similarity-notice")).toContainText("Downloading the similarity model… 50%");
    await expect(page.getByTestId("palette-input")).toBeFocused();
    await expect(section).toContainText("By meaning");
    await expect(page.getByTestId("similarity-notice")).toHaveCount(0);
    expect(posts).toBe(1);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("detail-title")).toHaveText("Closed carrier");
  });
});
