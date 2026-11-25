// Anchored-commenting e2e (TCK-0026) — on a SPAWNED `ticket serve` over a
// HERMETIC temp project (same shape as e2e/editor.spec.ts; never the
// dogfood repo). The acceptance spine:
//
//  (a) ANCHOR EQUIVALENCE — a scripted browser selection's captured POST
//      body {from,to,src_text} must EQUAL the CLI-computed extraction for
//      the same span (ground truth seeded once via the BUILT binary:
//      `comment add` with a wrong --src-text so the STORED row carries the
//      Rust extraction — extraction wins), including multibyte/astral
//      spans where a UTF-16 miscount would shift the anchor, and ENTITY
//      spans (&amp;/&#38;-style — the source form must come back out).
//  (b) LIFECYCLE — close/reopen styling + header count, edit, soft remove
//      hidden until the `show removed` toggle.
//  (c) RE-ANCHOR ROUND TRIP — comment via the UI, edit the doc via a CLI
//      subprocess (insert above → highlight moves; text replaced → drifted
//      marker, never hidden).
//  (d) TWO-TAB SSE — a comment added in one tab appears in the other.
//  (e) BELOW-FOLD COMPOSER (F3) — a near-bottom selection's composer must
//      stay in the viewport (Save pointer-reachable, not just DOM-clickable).
//  (f) DIRTY-PANE LOCK (F4) — a composer opened while clean CLOSES when
//      the pane goes dirty; no POST escapes the lock.
//  (g) READING PRESENCE (TCK-0061) — anchored comments band their
//      paragraph, the read view's thread chip counts the pane's open
//      threads and jumps to the first, and drifted rows count WITHOUT
//      banding.
//  (h) TCK-0099 — a mid-word drag snaps to the word before mapping (the
//      stored row is the snapped span, byte-equal to the CLI extraction),
//      the marker tooltip reads the comment's first line, the floating
//      Comment button wears the theme, and the Comments tab lists the
//      thread and jumps to it.
//  (i) a comment on the report opens there.
//  (j) TCK-thtz: a live event that changes nothing in the document on
//      screen leaves it alone, the reader's selection included.
//  (k) TCK-js4j: a selection in a wrapped bullet, quote or code block is
//      stored as the text that was selected, and marks it.
//  (l) TCK-pksg: a live event leaves the focus and the caret of a comment
//      being edited where they are.

import { expect, test } from "@playwright/test";
import { nextFrames, useProject } from "./fixture.ts";
import { selectInPreview } from "./helpers.ts";

// --- test-side char arithmetic (code points = Rust chars; independent of
// the SPA engine modules — the CLI is the oracle that makes it honest) ----

/** The canonical fixture lines (1-based) with char spans computed by
 * code-point counting, exactly like the Rust DocMap would. */
function lineSpan(doc: string, lineNo: number, needle: string): { from: string; to: string } {
  const lines = doc.replace(/\n+$/, "").split("\n");
  const line = lines[lineNo - 1] ?? "";
  const chars = [...line];
  const n = [...needle];
  let start = -1;
  outer: for (let i = 0; i + n.length <= chars.length; i++) {
    for (let j = 0; j < n.length; j++) {
      if (chars[i + j] !== n[j]) continue outer;
    }
    start = i;
    break;
  }
  if (start === -1) throw new Error(`needle not on line ${lineNo}: ${needle}`);
  return { from: `L${lineNo}-C${start + 1}`, to: `L${lineNo}-C${start + n.length + 1}` };
}

interface CommentRow {
  id: string;
  from: string;
  to: string;
  src_text: string;
  text: string;
  status: string;
  drifted: boolean;
}

const FAKE_COMMENT = {
  id: "c-999999",
  date: "2026-08-24T18:00:00Z",
  target: "desc",
  target_revision: "0".repeat(16),
  from: "L1-C1",
  to: "L1-C2",
  src_text: "x",
  text: "intercepted",
  status: "open",
  drifted: false,
};

test.describe.configure({ mode: "serial" });

test.describe("anchored comments (spawned server, hermetic temp project)", () => {
  async function apiComments(id: string): Promise<CommentRow[]> {
    const response = await fetch(`${p.base}/api/projects/CMT/tasks/${id}`);
    expect(response.ok).toBeTruthy();
    const body = (await response.json()) as { data: { comments: CommentRow[] } };
    return body.data.comments;
  }

  // The anchor-equivalence fixture: the tricky sections in one doc.
  const EQ_DOC = [
    "# Anchor equivalence fixture",
    "",
    "The cat jumps on the table.",
    "",
    "CJK run: 项目看板 contains multibyte 汉字, emoji 😀 astral.",
    "",
    "```rust",
    'fn main() { let s = "😀 注释"; }',
    "```",
    "",
    "Tail paragraph.",
    "",
    // Entity spans (F1): the browser must map the DECODED rendered text
    // back to the SOURCE form ("fish & chips" -> "fish &amp; chips").
    "Entities: fish &amp; chips, a &lt; b, &copy; team, num &#38; more.",
    "",
  ].join("\n");
  const ASCII_SPAN = lineSpan(EQ_DOC, 3, "The cat jumps on the table.");
  const CJK_SPAN = lineSpan(EQ_DOC, 5, "项目看板 contains");
  const ASTRAL_SPAN = lineSpan(EQ_DOC, 5, "emoji 😀 astral");
  const ENTITY_SPAN = lineSpan(EQ_DOC, 13, "fish &amp; chips");
  const ENTITY_NUM_SPAN = lineSpan(EQ_DOC, 13, "num &#38; more");

  const LIFE_DOC = "# Lifecycle host\n\nThe anchored sentence lives here.\n\nAfter line.\n";
  const MOVE_DOC = "# Reanchor host\n\nLine A above.\n\nThe movable sentence lives here.\n\nAfter.\n";
  const TWO_DOC = "# Two tab host\n\nThe watched sentence lives here.\n";
  // (e): tall enough that the preview scrolls and the last paragraph can
  // sit at the bottom edge of the viewport.
  const FOLD_DOC = [
    "# Below fold host",
    "",
    ...Array.from({ length: 30 }, (_, i) => `Filler paragraph ${i} with enough words to give the preview real height.`),
    "",
    "The final below-fold sentence lives here.",
    "",
  ].join("\n");
  const LOCK_DOC = "# Dirty lock host\n\nThe locked sentence lives here.\n";
  const SNAP_DOC = "# Snap host\n\nThese notes describe the import flow.\n";

  const p = useProject("CMT", () => {
    cli(["task", "new", "Anchor equivalence host", "--status", "todo"]); // CMT-0001
    cli(["task", "new", "Lifecycle host", "--status", "todo"]); // CMT-0002
    cli(["task", "new", "Reanchor host", "--status", "todo"]); // CMT-0003
    cli(["task", "new", "Two tab host", "--status", "todo"]); // CMT-0004
    cli(["task", "new", "Below fold host", "--status", "todo"]); // CMT-0005
    cli(["task", "new", "Dirty lock host", "--status", "todo"]); // CMT-0006
    cli(["task", r("CMT-0001"), "desc", "set"], { input: EQ_DOC });
    cli(["task", r("CMT-0002"), "desc", "set"], { input: LIFE_DOC });
    cli(["task", r("CMT-0003"), "desc", "set"], { input: MOVE_DOC });
    cli(["task", r("CMT-0004"), "desc", "set"], { input: TWO_DOC });
    cli(["task", r("CMT-0005"), "desc", "set"], { input: FOLD_DOC });
    cli(["task", "new", "Snap host", "--status", "todo"]); // CMT-0007
    cli(["task", r("CMT-0006"), "desc", "set"], { input: LOCK_DOC });
    cli(["task", r("CMT-0007"), "desc", "set"], { input: SNAP_DOC });
    cli(["task", "new", "Selection host", "--status", "todo"]); // CMT-0008
    cli(["task", r("CMT-0008"), "desc", "set"], { input: "The selected sentence lives here.\n" });
    cli(["task", r("CMT-0008"), "spec", "set"], { input: "Plain spec.\n" });

    // GROUND TRUTH (built binary, once): the stored rows carry the Rust
    // extraction — the deliberately wrong --src-text only warns.
    cli(["task", r("CMT-0001"), "comment", "add", "--target", "desc", "--from", ASCII_SPAN.from, "--to", ASCII_SPAN.to, "--src-text", "WRONG"], {
      input: "ground truth ascii",
    });
    cli(["task", r("CMT-0001"), "comment", "add", "--target", "desc", "--from", CJK_SPAN.from, "--to", CJK_SPAN.to, "--src-text", "WRONG"], {
      input: "ground truth cjk",
    });
    cli(["task", r("CMT-0001"), "comment", "add", "--target", "desc", "--from", ASTRAL_SPAN.from, "--to", ASTRAL_SPAN.to, "--src-text", "WRONG"], {
      input: "ground truth astral",
    });
    cli(["task", r("CMT-0001"), "comment", "add", "--target", "desc", "--from", ENTITY_SPAN.from, "--to", ENTITY_SPAN.to, "--src-text", "WRONG"], {
      input: "ground truth entity",
    });
    cli(["task", r("CMT-0001"), "comment", "add", "--target", "desc", "--from", ENTITY_NUM_SPAN.from, "--to", ENTITY_NUM_SPAN.to, "--src-text", "WRONG"], {
      input: "ground truth numeric",
    });

    // The lifecycle fixture's seeded comment covers the whole sentence
    // (33 chars → the end-of-line cursor is C34).
    cli(["task", r("CMT-0002"), "comment", "add", "--target", "desc", "--from", "L3-C1", "--to", "L3-C34"], {
      input: "seeded lifecycle comment",
    });
  });
  const { cli, r } = p;

  test("(a) anchor equivalence: the browser POST body equals the CLI extraction (ascii + multibyte + astral + entities)", async ({
    page,
  }) => {
    const truth = await apiComments(r("CMT-0001"));
    const byText = (needle: string): CommentRow => {
      const row = truth.find((c) => c.text === needle);
      expect(row, `ground-truth row for ${needle}`).toBeDefined();
      return row as CommentRow;
    };
    const ascii = byText("ground truth ascii");
    const cjk = byText("ground truth cjk");
    const astral = byText("ground truth astral");
    const entity = byText("ground truth entity");
    const numeric = byText("ground truth numeric");
    // The CLI extracted (not the wrong hint) — multibyte counted as chars.
    expect(ascii.src_text).toBe("The cat jumps on the table.");
    expect(cjk.src_text).toBe("项目看板 contains");
    expect(astral.src_text).toBe("emoji 😀 astral");
    expect(astral.from).toBe(ASTRAL_SPAN.from); // 😀 is ONE char to the CLI
    // The entity rows carry the SOURCE form (bytes the CLI extracted).
    expect(entity.src_text).toBe("fish &amp; chips");
    expect(numeric.src_text).toBe("num &#38; more");

    const captured: Array<Record<string, string>> = [];
    await page.route("**/api/projects/*/tasks/*/comments", async (route) => {
      const request = route.request();
      if (request.method() === "POST") {
        captured.push(request.postDataJSON() as Record<string, string>);
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: JSON.stringify({ ok: true, data: FAKE_COMMENT }),
        });
        return;
      }
      await route.continue();
    });

    await page.goto(r(`${p.base}/CMT/t/CMT-0001`));
    // D4 (TCK-0035): the split preview lives inside an explicit edit
    // session now — the anchored-selection battery runs there.
    await page.getByTestId("editor-edit").click();
    await expect(page.getByTestId("editor-preview").getByTestId("md-render")).toBeVisible();

    // NOTE: the loop needles are RENDERED substrings (entities decode).
    const battery: Array<[string, CommentRow]> = [
      ["The cat jumps on the table.", ascii],
      ["项目看板 contains", cjk],
      ["emoji 😀 astral", astral],
      ["fish & chips", entity],
      ["num & more", numeric],
    ];
    for (const [needle, expected] of battery) {
      await selectInPreview(page, needle);
      await expect(page.getByTestId("comment-action")).toBeVisible();
      await page.getByTestId("comment-action").click();
      const composer = page.getByTestId("comment-composer");
      await expect(composer).toBeVisible();
      // The quote always shows the SOURCE form (entity spans included).
      await expect(page.getByTestId("comment-composer-quote")).toContainText(expected.src_text);
      // TCK-0099: the range rides the quote's data-range/tooltip only.
      await expect(page.getByTestId("comment-composer-quote")).toHaveAttribute(
        "data-range",
        `${expected.from}→${expected.to}`,
      );
      await page.getByTestId("comment-composer-text").fill(`browser ${needle}`);
      await page.getByTestId("comment-composer-save").click();
      await expect(composer).toHaveCount(0);
    }
    await page.unroute("**/api/projects/*/tasks/*/comments");
    expect(captured).toHaveLength(battery.length);
    for (let i = 0; i < battery.length; i++) {
      const [needle, expected] = battery[i] as [string, CommentRow];
      expect(captured[i]).toEqual({
        target: "desc",
        from: expected.from,
        to: expected.to,
        src_text: expected.src_text, // the SOURCE form, byte-equal to the CLI
        text: `browser ${needle}`, // the typed body carries the RENDERED needle
      });
    }
  });

  test("(b) lifecycle: resolve/reopen styling + count, edit, remove hidden until the filter's removed level", async ({
    page,
  }) => {
    const [seeded] = await apiComments(r("CMT-0002"));
    if (!seeded) throw new Error("the seeded lifecycle comment is missing");
    await page.goto(r(`${p.base}/CMT/t/CMT-0002`));
    const mark = page.locator(`[data-testid="comment-mark"][data-comment-id="${seeded.id}"]`);
    await expect(mark).toBeVisible();
    await expect(page.getByTestId("open-comments-count")).toHaveText("1 open comment");

    // Resolve (TCK-0099: the action reads "Resolve"; the stored status is
    // `closed`): the zero chip is GONE (TCK-0052: not rendered, never
    // display:none), and at the filter's default "open" level the
    // resolved mark steps out of the reading view…
    await mark.first().click();
    await expect(page.getByTestId("comment-thread")).toBeVisible();
    await expect(page.getByTestId("thread-close")).toHaveText("Resolve");
    await page.getByTestId("thread-close").click();
    await expect(page.getByTestId("open-comments-count")).toHaveCount(0, { timeout: 5000 });
    await expect(page.getByTestId("thread-status")).toHaveText("resolved");
    await expect(mark).toHaveCount(0);
    // …and the "Open + resolved" level brings it back dimmed.
    await page.getByTestId("comment-filter").selectOption("resolved");
    await expect(mark.first()).toHaveAttribute("data-status", "closed");
    await expect(mark.first()).toHaveClass(/closed/);

    // Reopen: count back to 1.
    await page.getByTestId("thread-reopen").click();
    await expect(page.getByTestId("open-comments-count")).toHaveText("1 open comment", {
      timeout: 5000,
    });
    await expect(mark.first()).toHaveAttribute("data-status", "open");

    // Edit: the thread text updates.
    await page.getByTestId("thread-edit").click();
    await page.getByTestId("thread-edit-text").fill("edited by e2e");
    await page.getByTestId("thread-edit-save").click();
    await expect(page.getByTestId("thread-text")).toContainText("edited by e2e", { timeout: 5000 });

    // Remove (soft): hidden until the toggle.
    await page.getByTestId("thread-remove").click();
    await expect(mark).toHaveCount(0, { timeout: 5000 });
    await expect(page.getByTestId("open-comments-count")).toHaveCount(0); // TCK-0052
    await page.getByTestId("comment-filter").selectOption("all");
    await expect(mark.first()).toBeVisible();
    await expect(mark.first()).toHaveClass(/removed/);
    // The popover shows the removed chip; no lifecycle actions anymore.
    await mark.first().click();
    await expect(page.getByTestId("thread-removed")).toBeVisible();
    await expect(page.getByTestId("thread-close")).toHaveCount(0);
    await expect(page.getByTestId("thread-remove")).toHaveCount(0);
  });

  test("(c) re-anchor round trip: UI comment → CLI edit → highlight moved; deleted text → drifted notice", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/CMT/t/CMT-0003`));
    await selectInPreview(page, "The movable sentence lives here.");
    await expect(page.getByTestId("comment-action")).toBeVisible();
    await page.getByTestId("comment-action").click();
    await page.getByTestId("comment-composer-text").fill("watch this sentence");
    await page.getByTestId("comment-composer-save").click();
    await expect(page.getByTestId("comment-composer")).toHaveCount(0); // saved

    const created = (await apiComments(r("CMT-0003"))).find((c) => c.text === "watch this sentence");
    expect(created).toBeDefined();
    const mark = page.locator(`[data-testid="comment-mark"][data-comment-id="${created?.id}"]`);
    await expect(mark.first()).toBeVisible({ timeout: 5000 });
    await expect(mark.first()).toHaveText(/movable sentence/);
    const before = { from: created?.from, to: created?.to };

    // CLI edit inserting a paragraph ABOVE the anchor: the server re-anchors.
    cli(["task", r("CMT-0003"), "desc", "set"], {
      input: MOVE_DOC.replace("Line A above.\n", "Line A above.\n\nInserted by CLI subprocess.\n"),
    });
    await page.reload();
    await expect(mark.first()).toBeVisible();
    await expect(mark.first()).toHaveText(/movable sentence/); // the highlight moved WITH the text
    const moved = (await apiComments(r("CMT-0003"))).find((c) => c.text === "watch this sentence");
    expect(moved?.from).not.toBe(before.from);
    expect(moved?.drifted).toBe(false);

    // CLI edit REPLACING the anchored text: drifted — marker, never hidden.
    cli(["task", r("CMT-0003"), "desc", "set"], {
      input: MOVE_DOC.replace(
        "The movable sentence lives here.",
        "Completely different content now.",
      ).replace("Line A above.\n", "Line A above.\n\nInserted by CLI subprocess.\n"),
    });
    await page.reload();
    const driftedMark = page.locator(`[data-testid="comment-mark"][data-comment-id="${created?.id}"]`);
    await expect(driftedMark).toHaveCount(0);
    const marker = page.locator(
      `[data-testid="comment-marker"][data-comment-id="${created?.id}"]`,
    );
    await expect(marker).toBeVisible();
    await expect(marker).toHaveAttribute("data-drifted", "true");
    await marker.click();
    await expect(page.getByTestId("thread-drifted")).toBeVisible();
    const driftedRow = (await apiComments(r("CMT-0003"))).find((c) => c.text === "watch this sentence");
    expect(driftedRow?.drifted).toBe(true);
  });

  test("(d) two-tab SSE: a comment in one tab appears in the other", async ({
    page,
    browser,
  }) => {
    const context2 = await browser.newContext();
    const page2 = await context2.newPage();
    try {
      await page.goto(r(`${p.base}/CMT/t/CMT-0004`));
      await page2.goto(r(`${p.base}/CMT/t/CMT-0004`));
      // D4 (TCK-0035): both tabs READ by default; the helper selects
      // inside the read doc (or the split preview when one is open).
      await expect(page2.getByTestId("md-render").first()).toBeVisible();
      await expect(page.getByTestId("md-render").first()).toBeVisible();

      await selectInPreview(page, "The watched sentence lives here.");
      await expect(page.getByTestId("comment-action")).toBeVisible();
      await page.getByTestId("comment-action").click();
      await page.getByTestId("comment-composer-text").fill("seen from the other tab");
      await page.getByTestId("comment-composer-save").click();
      await expect(page.getByTestId("comment-composer")).toHaveCount(0); // saved

      const created = (await apiComments(r("CMT-0004"))).find((c) => c.text === "seen from the other tab");
      expect(created).toBeDefined();
      // Tab 1 shows its own highlight…
      await expect(
        page.locator(`[data-testid="comment-mark"][data-comment-id="${created?.id}"]`).first(),
      ).toBeVisible({ timeout: 5000 });
      // …and tab 2 gets it via SSE (comment event → refetch → overlays).
      await expect(
        page2.locator(`[data-testid="comment-mark"][data-comment-id="${created?.id}"]`).first(),
      ).toBeVisible({ timeout: 6000 });
      await expect(page2.getByTestId("open-comments-count")).toHaveText("1 open comment", {
        timeout: 6000,
      });
    } finally {
      await context2.close();
    }
  });

  test("(e) below-fold composer: a near-bottom selection keeps Save inside the viewport (F3)", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/CMT/t/CMT-0005`));
    // D4 (TCK-0035): this F3 regression guards the SPLIT preview's panel
    // clamping — open the explicit edit session first.
    await page.getByTestId("editor-edit").click();
    await expect(page.getByTestId("editor-preview").getByTestId("md-render")).toBeVisible();
    const vh = page.viewportSize()?.height ?? 720;

    // Park the final paragraph at the bottom edge of the scrollports.
    const target = page.getByText("The final below-fold sentence lives here.");
    await target.evaluate((el) => el.scrollIntoView({ block: "end" }));
    const sel = (await target.boundingBox()) as { y: number; height: number };
    // Precondition (honest, not vacuous): the selection really is near the
    // bottom edge — the pre-fix composer would open below the fold here.
    expect(sel.y + sel.height).toBeGreaterThan(vh - 250);

    await selectInPreview(page, "The final below-fold sentence lives here.");
    await expect(page.getByTestId("comment-action")).toBeVisible();
    const actionBox = (await page.getByTestId("comment-action").boundingBox()) as {
      y: number;
      height: number;
    };
    expect(actionBox.y).toBeGreaterThanOrEqual(0);
    expect(actionBox.y + actionBox.height).toBeLessThanOrEqual(vh);

    await page.getByTestId("comment-action").click();
    const composer = page.getByTestId("comment-composer");
    await expect(composer).toBeVisible();
    // THE regression: Save is inside the viewport — pointer-reachable via
    // a real click (fixed elements below the fold cannot be scrolled to).
    const saveBox = (await page.getByTestId("comment-composer-save").boundingBox()) as {
      y: number;
      height: number;
    };
    expect(saveBox.y).toBeGreaterThanOrEqual(0);
    expect(saveBox.y + saveBox.height).toBeLessThanOrEqual(vh);
    // The composer FLIPPED above the near-bottom selection.
    expect(saveBox.y).toBeLessThan(sel.y);
    await page.getByTestId("comment-composer-cancel").click();
    await expect(composer).toHaveCount(0);
  });

  test("(f) dirty-pane lock: a composer opened while clean closes when the pane dirties; no POST escapes (F4)", async ({
    page,
  }) => {
    const captured: Array<Record<string, string>> = [];
    await page.route("**/api/projects/*/tasks/*/comments", async (route) => {
      const request = route.request();
      if (request.method() === "POST") {
        captured.push(request.postDataJSON() as Record<string, string>);
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: JSON.stringify({ ok: true, data: FAKE_COMMENT }),
        });
        return;
      }
      await route.continue();
    });

    await page.goto(r(`${p.base}/CMT/t/CMT-0006`));
    // D4 (TCK-0035): the dirty-lock lives in the split editor — open it.
    await page.getByTestId("editor-edit").click();
    await expect(page.getByTestId("editor-preview").getByTestId("md-render")).toBeVisible();
    await selectInPreview(page, "The locked sentence lives here.");
    await expect(page.getByTestId("comment-action")).toBeVisible();
    await page.getByTestId("comment-action").click();
    const composer = page.getByTestId("comment-composer");
    await expect(composer).toBeVisible();
    await expect(page.getByTestId("comments-locked")).toHaveCount(0);
    await page.getByTestId("comment-composer-text").fill("must never be stored");

    // One dirtying keystroke in the source pane flips `locked`…
    const source = await page.getByTestId("editor-source").inputValue();
    await page.getByTestId("editor-source").fill(`${source}x`);
    // …and the open composer is cancelled (draft discarded, no POST path).
    await expect(page.getByTestId("comments-locked")).toBeVisible();
    await expect(composer).toHaveCount(0);
    await expect(page.getByTestId("comment-composer-save")).toHaveCount(0);
    expect(captured).toHaveLength(0);

    // Save restores commenting (the lock note clears with it).
    await page.getByTestId("editor-save").click();
    await expect(page.getByTestId("comments-locked")).toHaveCount(0, { timeout: 5000 });
    await page.unroute("**/api/projects/*/tasks/*/comments");
  });

  test("(g) reading presence (TCK-0061): paragraph band, per-pane thread chip jumps to the first thread", async ({
    page,
  }) => {
    // Test (b) soft-removed the lifecycle host's seeded row, so seed a
    // fresh OPEN pair on the SAME paragraph — the chip must read "2
    // threads" and band the block once.
    const fullSpan = lineSpan(LIFE_DOC, 3, "The anchored sentence lives here.");
    const innerSpan = lineSpan(LIFE_DOC, 3, "anchored sentence");
    cli(["task", r("CMT-0002"), "comment", "add", "--target", "desc", "--from", fullSpan.from, "--to", fullSpan.to], {
      input: "band pair — full sentence",
    });
    cli(["task", r("CMT-0002"), "comment", "add", "--target", "desc", "--from", innerSpan.from, "--to", innerSpan.to], {
      input: "band pair — inner span",
    });
    const rows = await apiComments(r("CMT-0002"));
    const full = rows.find((c) => c.text === "band pair — full sentence");
    const inner = rows.find((c) => c.text === "band pair — inner span");
    expect(full && inner).toBeTruthy();

    await page.goto(r(`${p.base}/CMT/t/CMT-0002`));
    const band = page.locator('[data-testid="editor-read"] p.cmt-band');
    await expect(band).toHaveCount(1); // two comments, one paragraph, ONE band
    const bandText = await band.evaluate((el) => el.textContent?.replace(/💬/g, ""));
    expect(bandText).toContain("The anchored sentence lives here.");
    // The band IS the soft inset shadow (zero layout shift) — not a border.
    const shadow = await band.evaluate((el) => getComputedStyle(el).boxShadow);
    expect(shadow).toContain("inset");
    expect(shadow).not.toContain("none");

    // The chip counts the pane's open threads and jumps to the FIRST in
    // document order (L3-C1 = the full-sentence row).
    const chip = page.getByTestId("threads-count");
    await expect(chip).toHaveText("2 threads");
    await chip.click();
    const thread = page.getByTestId("comment-thread");
    await expect(thread).toBeVisible();
    expect(await thread.getAttribute("data-comment-id")).toBe(full?.id);
    await expect(thread.getByTestId("thread-text")).toContainText("band pair — full sentence");
    // The jumped-to mark is in view and the open thread lifts its band.
    await expect(
      page.locator(`[data-testid="comment-mark"][data-comment-id="${full?.id}"]`).first(),
    ).toBeVisible();
    await expect(page.locator("p.cmt-band.cmt-band-active")).toHaveCount(1);

    // Close both → the chip is GONE (TCK-0052: not rendered). TCK-0099:
    // at the filter's default "open" level the resolved pair steps out
    // (no band); the "Open + resolved" level restores the paragraph
    // presence, dimmed only.
    await page.getByTestId("thread-close").click();
    await expect(chip).toHaveText("1 thread", { timeout: 5000 });
    // Dismiss the popover so it can't intercept the inner mark's click.
    await page.getByTestId("thread-dismiss").click();
    await page.locator(`[data-testid="comment-mark"][data-comment-id="${inner?.id}"]`).first().click();
    await expect(thread).toHaveAttribute("data-comment-id", inner!.id);
    await page.getByTestId("thread-close").click();
    await expect(page.getByTestId("threads-count")).toHaveCount(0, { timeout: 5000 });
    await expect(band).toHaveCount(0);
    await page.getByTestId("comment-filter").selectOption("resolved");
    await expect(band).toHaveCount(1);
    const closedShadow = await band.evaluate((el) => getComputedStyle(el).boxShadow);
    expect(closedShadow).toContain("inset");

    // The drifted host (test (c) left CMT-0003's row drifted): NO band —
    // ADR 0001 §4 renders the marker only — but its open thread still
    // counts in the chip.
    await page.goto(r(`${p.base}/CMT/t/CMT-0003`));
    await expect(page.locator('[data-testid="editor-read"] .cmt-band')).toHaveCount(0);
    await expect(page.getByTestId("threads-count")).toHaveText("1 thread");
  });

  test("(h) TCK-0099: mid-word selection snaps to the word; tooltip, themed action, Comments tab jump", async ({
    page,
  }) => {
    await page.addInitScript(() => localStorage.setItem("ticket.spa.theme", "dark"));
    await page.goto(r(`${p.base}/CMT/t/CMT-0007`));
    await expect(page.getByTestId("editor-read").getByTestId("md-render")).toBeVisible();
    // "ote" — a drag that starts and ends INSIDE "notes".
    await selectInPreview(page, "ote");
    const action = page.getByTestId("comment-action");
    await expect(action).toBeVisible();
    // Dark mode: the action is the raised dark surface, not a light slab.
    const bg = await action.evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(bg).toBe("rgb(32, 40, 48)"); // --tk-surface-raised (dark)
    await action.click();
    const snapped = lineSpan(SNAP_DOC, 3, "notes");
    await expect(page.getByTestId("comment-composer-quote")).toHaveText("> notes");
    await expect(page.getByTestId("comment-composer-quote")).toHaveAttribute("data-range", `${snapped.from}→${snapped.to}`);
    await expect(page.getByTestId("comment-composer")).not.toContainText(/L\d+-C\d+/);
    await page.getByTestId("comment-composer-text").fill("Snapped to the word\nsecond line");
    await page.getByTestId("comment-composer-save").click();
    await expect(page.getByTestId("comment-composer")).toHaveCount(0);

    // The stored row IS the snapped span (the server's extraction agrees).
    await expect.poll(async () => (await apiComments(r("CMT-0007"))).length, { timeout: 5000 }).toBe(1);
    const [stored] = await apiComments(r("CMT-0007"));
    expect(stored).toMatchObject({ from: snapped.from, to: snapped.to, src_text: "notes" });

    // The marker's tooltip is the comment's first line, not coordinates.
    const marker = page.locator(`[data-testid="comment-marker"][data-comment-id="${stored!.id}"]`);
    await expect(marker).toHaveAttribute("title", "Snapped to the word");

    // The marker no longer overlaps the glyph after it.
    const gap = await marker.evaluate((el) => {
      const next = el.parentElement?.nextSibling;
      if (!next) return null;
      const range = document.createRange();
      range.setStart(next, 0);
      range.setEnd(next, 1);
      return range.getBoundingClientRect().left - el.getBoundingClientRect().right;
    });
    expect(gap).not.toBeNull();
    expect(gap!).toBeGreaterThanOrEqual(2);

    // The Comments tab lists it; the row jumps back to the anchor.
    await page.getByTestId("tab-comments").click();
    await expect(page.getByTestId("tab-comments")).toHaveText("Comments (1)");
    const row = page.locator(`[data-testid="comment-row"][data-comment-id="${stored!.id}"]`);
    await expect(row.getByTestId("comment-row-open")).toHaveText("notes");
    await expect(row.getByTestId("comment-row-text")).toContainText("Snapped to the word");
    await row.getByTestId("comment-row-open").click();
    await expect(page.getByTestId("tab-desc")).toHaveClass(/active/);
    await expect(page.getByTestId("comment-thread")).toHaveAttribute("data-comment-id", stored!.id);
    // The popover's resolve action reads Resolve; resolving drops the row
    // from the tab's default (open) level.
    await page.getByTestId("thread-close").click();
    await expect(page.getByTestId("thread-status")).toHaveText("resolved", { timeout: 5000 });
    await page.getByTestId("thread-dismiss").click();
    await page.getByTestId("tab-comments").click();
    await expect(page.getByTestId("comments-empty")).toHaveText("No comments match the filter.");
    await page.getByTestId("comment-filter").selectOption("resolved");
    await expect(row).toHaveAttribute("data-status", "closed");
  });

  // TCK-5mw7, TCK-071v.
  test("(i) a comment on the report is listed, and opens on the report", async ({ page }) => {
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(String(error)));
    cli(["task", "new", "Report host", "--status", "todo"]); // CMT-0009
    const id = r("CMT-0009");
    cli(["task", id, "desc", "set"], { input: "Plain description.\n" });
    cli(["task", id, "report", "set"], { input: "## Result\nIt works.\n" });
    cli(["task", id, "comment", "add", "--target", "report", "--from", "L2-C1", "--to", "L2-C3"], {
      input: "Does it?",
    });
    await page.goto(`${p.base}/CMT/t/${id}?tab=comments`);
    const row = page.getByTestId("comment-row");
    await expect(row).toContainText("Report");
    await expect(row.getByTestId("comment-row-text")).toContainText("Does it?");
    await row.getByTestId("comment-row-open").click();
    await expect(page.getByTestId("tab-report")).toHaveClass(/active/);
    await expect(page.getByTestId("comment-thread")).toContainText("Does it?");
    await page.getByTestId("thread-dismiss").click();
    await page.getByTestId("tab-desc").click();
    await expect(page.getByText("Plain description.")).toBeVisible();
    await expect(page.locator('[data-testid="comment-mark"]')).toHaveCount(0);
    expect(errors).toEqual([]);
  });

  test("(j) TCK-thtz: a live event that changes nothing in the document keeps the reader's selection", async ({
    page,
  }) => {
    const id = r("CMT-0008");
    await page.goto(`${p.base}/CMT/t/${id}`);
    const sentence = "The selected sentence lives here.";
    await selectInPreview(page, sentence);
    const selected = (): Promise<string> => page.evaluate(() => String(document.getSelection()));
    expect(await selected()).toBe(sentence);
    await expect(page.getByTestId("comment-action")).toBeVisible();

    // A comment on the spec, then a move of this ticket: each refetches the page.
    cli(["task", id, "comment", "add", "--target", "spec", "--from", "L1-C1", "--to", "L1-C6"], { input: "Which?" });
    await expect(page.getByTestId("open-comments-count")).toHaveText("1 open comment");
    expect(await selected()).toBe(sentence);
    cli(["task", id, "move", "doing"]);
    await expect(page.getByTestId("header-status")).toHaveValue("doing");
    expect(await selected()).toBe(sentence);

    // The action is still there, and comments on what is selected.
    await page.getByTestId("comment-action").click();
    await expect(page.getByTestId("comment-composer-quote")).toContainText(sentence);
  });

  test("(k) TCK-js4j: wrapped lines of a bullet, a quote and code are quoted as selected", async ({ page }) => {
    const id = JSON.parse(cli(["task", "new", "Wrapped host", "--status", "todo"], { json: true })).data.id as string;
    cli(["task", id, "desc", "set"], {
      input: [
        "- first line of a bullet",
        "  second line is here",
        "  third line too",
        "",
        "> a quote that",
        "> goes on 项目 😀 here",
        "",
        "1. steps",
        "",
        "   ```sh",
        "   first command",
        "   second command",
        "   ```",
        "",
        "The end.",
        "",
      ].join("\n"),
    });
    await page.goto(`${p.base}/CMT/t/${id}`);
    await expect(page.locator(".cdoc-host pre")).toHaveText("first command\nsecond command");
    await expect(page.locator(".cdoc-host p").last()).toHaveText("The end.");
    const selections = ["second line", "third line too", "项目 😀 here", "second command", "The end"];
    for (const text of selections) {
      await selectInPreview(page, text);
      await page.getByTestId("comment-action").click();
      await page.getByTestId("comment-composer-text").fill(`on ${text}`);
      await page.getByTestId("comment-composer-save").click();
      // Its sign is in the mark.
      await expect(page.locator('[data-testid="comment-mark"]').filter({ hasText: text })).toHaveText(`${text}💬`);
    }
    const rows = JSON.parse(cli(["task", id, "comment", "list"], { json: true })).data.rows as CommentRow[];
    expect(rows.map((row) => [row.text, row.src_text, row.drifted])).toEqual(
      selections.map((text) => [`on ${text}`, text, false]),
    );
  });

  test("(l) TCK-pksg: a live event keeps the focus and the caret of a comment being edited", async ({ page }) => {
    const id = JSON.parse(cli(["task", "new", "Focus host", "--status", "todo"], { json: true })).data.id as string;
    cli(["task", id, "desc", "set"], { input: "A commented line.\n" });
    cli(["task", id, "comment", "add", "--target", "desc", "--from", "L1-C3", "--to", "L1-C12"], { input: "Why?" });
    await page.goto(`${p.base}/CMT/t/${id}`);
    await page.getByTestId("comment-marker").click();
    await page.getByTestId("thread-edit").click();
    const area = page.getByTestId("thread-edit-text");
    await area.fill("one three");
    await area.evaluate((el) => (el as HTMLTextAreaElement).setSelectionRange(4, 4));

    // A comment on this document, then a move: each brings the thread again.
    cli(["task", id, "comment", "add", "--target", "desc", "--from", "L1-C1", "--to", "L1-C2"], { input: "Which?" });
    await expect(page.getByTestId("comment-marker")).toHaveCount(2);
    await nextFrames(page); // a panel takes the focus a frame later
    await expect(area).toBeFocused();
    cli(["task", id, "move", "doing"]);
    await expect(page.getByTestId("header-status")).toHaveValue("doing");
    await nextFrames(page);
    await expect(area).toBeFocused();
    await page.keyboard.type("two ");
    await expect(area).toHaveValue("one two three");
  });
});
