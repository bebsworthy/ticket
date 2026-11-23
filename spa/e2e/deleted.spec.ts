// The soft-deleted ticket's detail page (TCK-c04z) on a SPAWNED hermetic
// `ticket serve` (useProject): a deep link to a tombstone shows the
// deleted banner and no write affordance, Restore brings the live page
// back without a reload, the page follows a CLI delete/restore live (the
// watcher's synthesized `deleted`/`restored` task events), and the board
// keeps a tombstone off its columns.

import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { useProject, settle, trackWrites } from "./fixture.ts";
import { card, sseProbe } from "./helpers.ts";

test.describe("a soft-deleted ticket's detail page", () => {
  const p = useProject("DEL", () => {
    cli(["task", "new", "Tombstone host", "--status", "todo"]); // DEL-0001
    cli(["task", "new", "Live then deleted", "--status", "todo"]); // DEL-0002
    cli(["task", "new", "Board tombstone", "--status", "todo"]); // DEL-0003
    cli(["task", "new", "Related neighbour", "--status", "todo"]); // DEL-0004
    cli(["task", r("DEL-0001"), "desc", "set"], {
      input: "# Tombstone host\n\nThe anchored sentence lives here.\n",
    });
    cli(["task", r("DEL-0001"), "comment", "add", "--target", "desc", "--from", "L3-C1", "--to", "L3-C34"], {
      input: "Still readable after the delete.",
    });
    cli(["task", r("DEL-0001"), "question", "add"], {
      input: '{"question":"Keep this one?","suggestions":[{"text":"yes"},{"text":"no"}]}',
    });
    cli(["task", r("DEL-0001"), "link", "add", "related", r("DEL-0004")]);
    cli(["task", "new", "Assets kept", "--status", "todo"]); // DEL-0005
    writeFileSync(join(p.dir, "notes.md"), "# Kept notes\n");
    cli(["task", r("DEL-0005"), "asset", "add", join(p.dir, "notes.md"), "--caption", "The notes"]);
  });
  const { cli, r } = p;

  /** The page's own event stream is open (the server registered the
   * subscriber before answering), so a later CLI write reaches it. */
  function streamOpen(page: Page): Promise<unknown> {
    return page.waitForResponse((response) => response.url().endsWith("/api/projects/DEL/events"));
  }

  test("a cold deep link shows the banner and no write affordance; Restore brings it back", async ({ page }) => {
    cli(["task", r("DEL-0001"), "delete"]);
    const writes = trackWrites(page);
    await page.goto(r(`${p.base}/DEL/t/DEL-0001`));

    const banner = page.getByTestId("detail-deleted");
    await expect(banner).toBeVisible();
    await expect(banner).toContainText("this ticket is soft-deleted and read-only.");
    await expect(page.getByTestId("detail-restore-cli")).toHaveText(r("ticket task DEL-0001 restore"));
    await expect(page.getByTestId("detail-deleted-at")).toBeVisible();
    // The document and its thread still read; nothing writes.
    await expect(page.getByTestId("md-render")).toContainText("The anchored sentence lives here.");
    await expect(page.getByTestId("editor-edit")).toHaveCount(0);
    await expect(page.getByTestId("title-edit")).toHaveCount(0);
    await expect(page.getByTestId("copy-brief")).toHaveCount(0);
    await expect(page.getByTestId("relations-add")).toHaveCount(0);
    await expect(page.getByTestId("relations-remove")).toHaveCount(0);
    await expect(page.getByTestId("relations-chip")).toHaveCount(1); // the related link, still navigable
    await expect(page.locator("select[data-testid=header-status]")).toHaveCount(0);
    await expect(page.getByTestId("similar-panel")).toHaveCount(0);
    await page.getByTestId("comment-marker").first().click();
    const thread = page.getByTestId("comment-thread");
    await expect(thread).toContainText("Still readable after the delete.");
    await expect(thread.getByTestId("thread-close")).toHaveCount(0);
    await expect(thread.getByTestId("thread-edit")).toHaveCount(0);
    await thread.getByTestId("thread-dismiss").click();
    await page.getByTestId("tab-questions").click();
    await expect(page.getByTestId("question-card")).toHaveCount(1);
    await expect(page.getByTestId("q-answer-open")).toHaveCount(0);
    await expect(page.getByTestId("q-decide")).toHaveCount(0);
    await settle(page);
    expect(writes()).toEqual([]);

    await page.getByTestId("tab-desc").click();
    await page.getByTestId("detail-restore").click();
    await expect(banner).toBeHidden();
    await expect(page.getByTestId("editor-edit")).toBeVisible();
    await expect(page.getByTestId("title-edit")).toBeVisible();
    expect(writes()).toEqual([`POST /api/projects/DEL/tasks/${r("DEL-0001")}/restore`]);
    const shown = JSON.parse(cli(["task", r("DEL-0001")], { json: true })) as { data: { deleted: boolean } };
    expect(shown.data.deleted).toBe(false);
  });

  test("live: a CLI delete raises the banner, a CLI restore takes it down — no reload", async ({ page }) => {
    const open = streamOpen(page);
    await page.goto(r(`${p.base}/DEL/t/DEL-0002`));
    await open;
    await expect(page.getByTestId("editor-edit")).toBeVisible();
    await expect(page.getByTestId("detail-deleted")).toHaveCount(0);
    let loads = 0;
    page.on("load", () => (loads += 1));

    const probe = await sseProbe(p.base, "DEL");
    try {
      cli(["task", r("DEL-0002"), "delete"]);
      await probe.next("task"); // the server broadcast it to every live stream
      await expect(page.getByTestId("detail-deleted")).toBeVisible();
      await expect(page.getByTestId("editor-edit")).toHaveCount(0);

      cli(["task", r("DEL-0002"), "restore"]);
      await probe.next("task");
      await expect(page.getByTestId("detail-deleted")).toHaveCount(0);
      await expect(page.getByTestId("editor-edit")).toBeVisible();
    } finally {
      probe.close();
    }
    expect(loads).toBe(0);
  });

  test("the assets still read: open, copy, versions, download; nothing adds, edits or removes (TCK-sf0w)", async ({ page }) => {
    cli(["task", r("DEL-0005"), "delete"]);
    const writes = trackWrites(page);
    await page.goto(r(`${p.base}/DEL/t/DEL-0005`));
    const panel = page.getByTestId("assets-panel");
    await expect(panel).toContainText("notes.md");
    await expect(panel).toContainText("The notes");
    for (const testid of ["asset-add", "asset-add-input", "asset-replace-input", "asset-choose"]) {
      await expect(page.getByTestId(testid)).toHaveCount(0);
    }
    const open = panel.locator('[data-testid^="asset-open-"]');
    await open.focus();
    for (const key of ["Delete", "F2"]) await page.keyboard.press(key);
    await page.evaluate(() => {
      const data = new DataTransfer();
      data.items.add(new File(["x"], "x.png", { type: "image/png" }));
      document.body.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
      document
        .querySelector('[data-testid="assets-panel"]')!
        .dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
    });
    await open.focus();
    await page.keyboard.press(".");
    await expect(page.getByRole("menuitem")).toHaveText([/^Open/, /^Copy reference/, "Versions (1)", "Download"]);
    await page.keyboard.press("Escape");
    await open.click();
    const viewer = page.getByTestId("asset-viewer");
    await expect(viewer.locator("h1")).toHaveText("Kept notes");
    await expect(viewer.getByTestId("asset-viewer-edit")).toHaveCount(0);
    await expect(viewer.getByTestId("asset-viewer-replace")).toHaveCount(0);
    await expect(viewer.getByTestId("asset-viewer-edit-caption")).toHaveCount(0);
    await settle(page);
    expect(writes()).toEqual([]);
  });

  test("the board does not list a deleted ticket", async ({ page }) => {
    cli(["task", r("DEL-0003"), "delete"]);
    await page.goto(`${p.base}/DEL`);
    await expect(card(page, r("DEL-0004"))).toBeVisible(); // the board rendered
    await expect(card(page, r("DEL-0003"))).toHaveCount(0);
  });
});
