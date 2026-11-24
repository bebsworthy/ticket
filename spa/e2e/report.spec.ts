// The report on the ticket page (TCK-071v) — MUTATING, so it runs against a
// SPAWNED `ticket serve` on a HERMETIC temp project (`useProject`).
//
// Covers: an empty report (the command to copy), writing one, a comment on a
// decision that follows an edit and survives a reload, an edit from elsewhere
// under an open editor, the drafts of the three documents beside each other,
// the palette's report match, the peek drawer, and the phone (360 px: no
// sideways scroll, write and read a comment). Set TICKET_E2E_SHOTS=<dir> to
// also save review screenshots (light, dark, phone).

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { devices, expect, test, type Page } from "@playwright/test";
import { useProject } from "./fixture.ts";
import { answerLeave, paletteResult, selectInPreview } from "./helpers.ts";

const shots = process.env.TICKET_E2E_SHOTS ?? "";

test.describe.configure({ mode: "serial" });

async function shot(page: Page, name: string): Promise<void> {
  if (!shots) return;
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, `${name}.png`) });
}

const REPORT = [
  "## Result",
  "Layouts load in one pass.",
  "",
  "## Decisions",
  "### Old layouts stay readable",
  "Chose a reader for both formats over a migration because files are shared. Undo cost: low. Source: my call",
  "",
  "## Left out",
  "Printing.",
  "",
  "## Checked",
  "`cargo test`; not checked on Windows.",
  "",
].join("\n");
const DECISION = "Chose a reader for both formats";

test.describe("the report on the ticket page (spawned server, hermetic project)", () => {
  const p = useProject("RPT", () => {
    cli(["task", "new", "Read both layout formats", "--status", "doing"]); // RPT-0001
    cli(["task", r("RPT-0001"), "desc", "set"], { input: "Layouts of either format load.\n" });
    cli(["task", r("RPT-0001"), "spec", "set"], { input: "# Plan\nOne reader.\n" });
    cli(["task", "new", "Three drafts", "--status", "doing"]); // RPT-0002
    cli(["task", "new", "A ticket with a report and everything else on it", "--status", "doing"]); // RPT-0003
    cli(["task", r("RPT-0003"), "report", "set"], { input: "## Result\nA zephyrous outcome.\n" });
  });
  const { cli, r } = p;

  const tab = (page: Page, name: string) => page.getByTestId(`tab-${name}`);
  const report = (id: string): string => cli(["task", r(id), "report"]);

  async function pageFits(page: Page): Promise<void> {
    const [scroll, width] = await page.evaluate(() => [document.documentElement.scrollWidth, innerWidth]);
    expect(scroll).toBeLessThanOrEqual(width!);
  }

  test("empty: the command to copy; written in the browser; another document's hash stays", async ({ page, context }) => {
    await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    const id = r("RPT-0001");
    await page.goto(`${p.base}/RPT/t/${id}`);
    await expect(page.getByTestId("editor-tabs").getByRole("button")).toHaveText([
      "Description",
      "Spec",
      "Report",
      "Comments",
      "Questions",
    ]);
    await tab(page, "report").click();
    await expect(page.getByTestId("editor-empty")).toContainText("No report yet");
    await expect(page.getByTestId("editor-empty-cli")).toHaveText(`ticket task ${id} report template`);
    await shot(page, "empty-light");
    await page.getByTestId("editor-empty-cli").click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(`ticket task ${id} report template`);
    await page.getByTestId("sync-summary").click();
    await expect(page.getByTestId("meta-report-hash")).toHaveCount(0);
    const spec = await page.getByTestId("meta-spec-hash").textContent();

    await page.keyboard.press("e");
    await expect(page.getByTestId("editor-source")).toHaveAttribute("data-tab", "report");
    await page.getByTestId("editor-source").fill(REPORT);
    await expect(tab(page, "report")).toContainText("•");
    await shot(page, "edit-light");
    await page.keyboard.press("ControlOrMeta+s");
    await expect(page.getByTestId("editor-toast").filter({ hasText: "report: 0 → 12 lines" })).toBeVisible();
    await expect(page.getByTestId("editor-read")).toContainText(DECISION);
    expect(report("RPT-0001")).toBe(REPORT);
    await expect(page.getByTestId("meta-report-hash")).toBeVisible();
    await expect(page.getByTestId("meta-spec-hash")).toHaveText(spec!);
  });

  test("a comment on a decision: reload, deep link, jump from Comments, an edit moves it", async ({ page }) => {
    const id = r("RPT-0001");
    await page.goto(`${p.base}/RPT/t/${id}?tab=report`);
    await expect(page.getByTestId("editor-read")).toContainText(DECISION);
    await selectInPreview(page, DECISION);
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-text").fill("Why not migrate them?");
    await page.getByTestId("comment-composer-save").click();
    await expect(page.getByTestId("comment-mark")).toContainText(DECISION);
    await expect(page.getByTestId("threads-count")).toHaveText("1 thread");

    await page.reload();
    await expect(tab(page, "report")).toHaveClass(/active/);
    await expect(page.getByTestId("comment-mark")).toContainText(DECISION);
    await page.emulateMedia({ colorScheme: "dark" });
    await page.getByTestId("threads-count").click();
    await expect(page.getByTestId("comment-thread")).toContainText("Why not migrate them?");
    await expect(page.getByTestId("thread-meta")).toContainText("report");
    await shot(page, "read-dark");
    await page.emulateMedia({ colorScheme: "light" });
    await shot(page, "read-light");
    await page.getByTestId("thread-dismiss").click();

    // It is on no other document.
    for (const other of ["desc", "spec"]) {
      await tab(page, other).click();
      await expect(page.getByTestId("commentable-doc")).toHaveAttribute("data-target", other);
      await expect(page.getByTestId("comment-mark")).toHaveCount(0);
      await expect(page.getByTestId("threads-count")).toHaveCount(0);
    }
    await tab(page, "comments").click();
    const row = page.getByTestId("comment-row");
    await expect(row).toContainText("Report");
    await shot(page, "comments-light");
    await row.getByTestId("comment-row-open").click();
    await expect(tab(page, "report")).toHaveClass(/active/);
    await expect(page.getByTestId("comment-thread")).toContainText("Why not migrate them?");
    await page.getByTestId("thread-dismiss").click();

    // Text above it, written elsewhere: the page follows, the comment moves.
    cli(["task", id, "report", "set"], { input: `Summary first.\n\n${REPORT}` });
    await expect(page.getByTestId("editor-read")).toContainText("Summary first.", { timeout: 5000 });
    await expect(page.getByTestId("comment-mark")).toContainText(DECISION);
    expect(cli(["task", id, "comment", "list", "--target", "report"])).toContain("L8-C1");
  });

  test("an open editor: changed elsewhere it keeps the draft and says so on its tab only", async ({ page }) => {
    const id = r("RPT-0001");
    await page.goto(`${p.base}/RPT/t/${id}?tab=report&edit=1`);
    const source = page.getByTestId("editor-source");
    // Clean: it follows.
    await expect(source).toHaveValue(/Summary first/);
    cli(["task", id, "report", "append"], { input: "Appended elsewhere.\n" });
    await expect(source).toHaveValue(/Appended elsewhere/, { timeout: 5000 });
    // Unsaved: it does not.
    await source.fill("My draft.\n");
    cli(["task", id, "report", "append"], { input: "And again.\n" });
    await expect(page.getByTestId("external-change")).toBeVisible({ timeout: 5000 });
    await expect(source).toHaveValue("My draft.\n");
    await expect(tab(page, "report")).toContainText("!");
    await expect(tab(page, "spec")).toHaveText("Spec");
    await shot(page, "stale-light");
    await page.getByTestId("editor-reload").click();
    await expect(source).toHaveValue(/And again/);
  });

  test("unsaved drafts of all three save one after the other, none refused", async ({ page }) => {
    const id = r("RPT-0002");
    await page.goto(`${p.base}/RPT/t/${id}`);
    for (const doc of ["desc", "spec", "report"]) {
      await tab(page, doc).click();
      if (doc !== "desc") await answerLeave(page, "leave"); // the one before is unsaved
      if (doc === "desc") await page.keyboard.press("e");
      await page.getByTestId("editor-source").fill(`The ${doc}.\n`);
      await expect(tab(page, doc)).toContainText("•");
    }
    for (const doc of ["report", "desc", "spec"]) {
      await tab(page, doc).click();
      await expect(page.getByTestId("editor-source")).toHaveValue(`The ${doc}.\n`);
      await page.getByTestId("editor-save").click();
      await expect(page.getByTestId("editor-read")).toContainText(`The ${doc}.`);
      await expect.poll(() => cli(["task", id, doc])).toBe(`The ${doc}.\n`);
    }
    await expect(page.getByText("changed elsewhere")).toHaveCount(0);
  });

  test("⌘K labels a match in the report and opens it there", async ({ page }) => {
    await page.goto(`${p.base}/RPT`);
    await page.keyboard.press("ControlOrMeta+k");
    await page.getByTestId("palette-input").fill("zephyrous");
    const row = paletteResult(page, r("RPT-0003"));
    await expect(row).toContainText("report match");
    await shot(page, "palette-light");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(new RegExp(`/t/${r("RPT-0003")}\\?tab=report$`));
    await expect(page.getByTestId("editor-read")).toContainText("A zephyrous outcome.");
  });

  test("the peek drawer has the tab; its tabs fit", async ({ page }) => {
    await page.goto(`${p.base}/RPT/board?peek=${r("RPT-0003")}`);
    const peek = page.getByTestId("peek");
    await peek.getByTestId("tab-report").click();
    await expect(peek.getByTestId("editor-read")).toContainText("A zephyrous outcome.");
    const [inner, outer] = await peek
      .getByTestId("editor-tabs")
      .evaluate((el) => [el.scrollWidth, el.clientWidth]);
    expect(inner!).toBeLessThanOrEqual(outer!);
    await shot(page, "peek-light");
  });

  test("phone: five tabs at 360 px, read, comment, edit", async ({ browser }) => {
    const id = r("RPT-0003");
    cli(["task", id, "question", "add"], { input: "# Which format first?\n\nContext.\n\n- old\n- new\n" });
    cli(["task", id, "comment", "add", "--target", "report", "--from", "L2-C1", "--to", "L2-C2"], {
      input: "Looks right.",
    });
    const { defaultBrowserType: _, ...phone } = devices["iPhone 13"];
    const context = await browser.newContext({ ...phone, viewport: { width: 360, height: 740 } });
    const page = await context.newPage();
    await page.goto(`${p.base}/RPT/t/${id}?tab=report`);
    await expect(page.getByTestId("editor-read")).toContainText("zephyrous outcome.");
    await expect(tab(page, "comments")).toHaveText("Comments (1)");
    await expect(tab(page, "questions")).toHaveText("Questions (1)");
    const inView = async (): Promise<void> => {
      await pageFits(page);
      for (const name of ["desc", "spec", "report", "comments", "questions"]) {
        const box = (await tab(page, name).boundingBox())!;
        expect(box.x, name).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width, name).toBeLessThanOrEqual(360);
      }
    };
    await inView();
    await shot(page, "phone-read-light");
    await selectInPreview(page, "zephyrous outcome");
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-text").fill("Which one?");
    await page.getByTestId("comment-composer-save").click();
    await expect(tab(page, "comments")).toHaveText("Comments (2)");

    await page.getByTestId("editor-edit").click();
    await page.getByTestId("editor-source").fill("## Result\nA zephyrous outcome.\n\n## Decisions\nNone.\n");
    await expect(tab(page, "report")).toContainText("•");
    await inView();
    await page.emulateMedia({ colorScheme: "dark" });
    await shot(page, "phone-edit-dark");
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("editor-read")).toContainText("None.");
    await expect(page.getByTestId("comment-mark")).toHaveCount(2);
    await shot(page, "phone-read-dark");
    expect(report("RPT-0003")).toContain("## Decisions\nNone.");
    await context.close();
  });
});
