// Mobile e2e (TCK-0078) — the acceptance surface for the touch/viewport
// pass, run ONLY under the mobile Playwright project (iPhone 13 emulation:
// touch, 390×844, DPR 3, coarse pointer — the emulation is what turns the
// coarse-pointer CSS gates on). Same spawned-server shape as board.spec:
// a hermetic temp project (`useProject`, e2e/fixture.ts: real registry
// untouched), the built binary serving the BUILT dist. Mutations
// are legal here — nothing touches the dogfood project.
//
// Covers the ruled acceptance: cards no longer claim touch gestures
// (touch-action released; a touch press never arms the drag — while a
// mouse press still does), the shell fits 360px in ONE header row with nav,
// search, help, and the theme choice behind the menu button (TCK-0100) and
// no horizontal page scroll, the palette/help entries exist on touch (menu)
// and on desktop (header), a kebab Move-to…
// completes a status change by tap, and on the stacked detail the
// metadata leads while the edit-mode Save bar stays in the viewport.

import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { deflateSync } from "node:zlib";
import { expect, test } from "@playwright/test";
import { nextFrames, useProject } from "./fixture.ts";

test.describe.configure({ mode: "serial" });

test.describe("mobile (spawned server, hermetic temp project)", () => {
  const p = useProject("MOB", () => {
    cli(["task", "new", "Mobile fixture one", "--status", "todo"]); // MOB-0001
    cli(["task", "new", "Mobile fixture two", "--status", "idea"]); // MOB-0002
    cli(["task", "new", "Mobile fixture three", "--status", "doing"]); // MOB-0003
  });
  const { cli, r } = p;

  test("cards release touch gestures; a touch press never arms the drag (a mouse press still does)", async ({
    page,
  }) => {
    await page.goto(`${p.base}/MOB`);
    const card = page.locator(r('[data-id="MOB-0002"]'));
    await expect(card).toBeVisible();

    // The gesture contract: the card no longer claims touch pan gestures
    // (F1's `touch-action: none` is gone — browser semantics make this
    // the property a real finger scroll follows).
    const touchAction = await card.evaluate((el) => getComputedStyle(el).touchAction);
    expect(touchAction).not.toBe("none");

    // The drag gate (q-000015): dispatch real pointer sequences. A touch
    // press crossing the threshold must produce NO ghost; the identical
    // mouse sequence must produce one.
    const box = await card.boundingBox();
    if (!box) throw new Error("missing card box");
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    const press = (type: string) => ({
      pointerId: 1,
      pointerType: type,
      button: 0,
      buttons: 1,
      isPrimary: true,
      clientX: x,
      clientY: y,
      bubbles: true,
    });
    await card.dispatchEvent("pointerdown", press("touch"));
    await page.locator("body").dispatchEvent("pointermove", {
      ...press("touch"),
      clientX: x + 40,
      clientY: y + 40,
    });
    await expect(page.locator("[data-drag-ghost]")).toHaveCount(0);
    await page.locator("body").dispatchEvent("pointerup", {
      ...press("touch"),
      clientX: x + 40,
      clientY: y + 40,
    });

    await card.dispatchEvent("pointerdown", press("mouse"));
    await page.locator("body").dispatchEvent("pointermove", {
      ...press("mouse"),
      clientX: x + 40,
      clientY: y + 40,
    });
    await expect(page.locator("[data-drag-ghost]")).toBeVisible(); // mouse DnD unchanged
    await page.keyboard.press("Escape"); // cancel — state-neutral cleanup
    await expect(page.locator("[data-drag-ghost]")).toHaveCount(0);
    await expect(page.locator(r('[data-status="idea"] [data-id="MOB-0002"]'))).toBeVisible();
  });

  test("shell fits 360px: ONE header row; the menu reveals nav, search, help, theme; no horizontal scroll", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 360, height: 740 });
    await page.goto(`${p.base}/MOB`);
    await expect(page.getByTestId("board")).toBeVisible();

    // TCK-0100: the chrome is one compact row — switcher · + New · menu —
    // (TCK-0078's wrap took three rows, ~145px) and no visible "Project".
    const header = await page.locator("header.top").boundingBox();
    expect(header).not.toBeNull();
    expect(header!.height).toBeLessThan(64);
    for (const id of ["nav-home", "project-switcher", "nav-new-ticket", "nav-menu"]) {
      const box = await page.getByTestId(id).boundingBox();
      expect(box, id).not.toBeNull();
      expect(box!.x + box!.width, id).toBeLessThanOrEqual(360);
      expect(box!.y + box!.height, id).toBeLessThanOrEqual(header!.y + header!.height);
    }
    // The "Project" label is screen-reader-only now (a 1px clipped box).
    const label = await page.getByTestId("project-switcher-label").boundingBox();
    expect(label === null || label.width <= 1).toBe(true);
    await expect(page.getByTestId("nav-board")).toBeHidden();

    // The menu button reveals everything else, all inside 360px.
    const menu = page.getByTestId("nav-menu");
    await menu.click();
    await expect(menu).toHaveAttribute("aria-expanded", "true");
    for (const id of ["nav-board", "nav-themes", "nav-questions", "nav-palette", "nav-help", "theme-toggle"]) {
      const box = await page.getByTestId(id).boundingBox();
      expect(box, id).not.toBeNull();
      expect(box!.x, id).toBeGreaterThanOrEqual(0);
      expect(box!.x + box!.width, id).toBeLessThanOrEqual(360);
    }
    // Navigating from the menu closes it.
    await page.getByTestId("nav-themes").click();
    await expect(page.getByTestId("themes")).toBeVisible();
    await expect(menu).toHaveAttribute("aria-expanded", "false");
    await expect(page.getByTestId("nav-themes")).toBeHidden();
    // An outside tap closes it too.
    await menu.click();
    await expect(page.getByTestId("nav-board")).toBeVisible();
    await page.locator("main").click({ position: { x: 10, y: 300 } });
    await expect(menu).toHaveAttribute("aria-expanded", "false");

    const overflow = await page.evaluate(
      () => document.scrollingElement?.scrollWidth ?? document.documentElement.scrollWidth,
    );
    expect(overflow).toBeLessThanOrEqual(361);
  });

  test("palette + help: menu entries on a phone; visible header buttons on desktop (TCK-0100)", async ({ page, browser }) => {
    await page.goto(`${p.base}/MOB`);
    // Touch context: both live in the phone menu and both open.
    await page.getByTestId("nav-menu").click();
    const jump = page.getByTestId("nav-palette");
    await expect(jump).toBeVisible();
    await jump.click();
    await expect(page.getByTestId("command-palette")).toBeVisible();
    await page.keyboard.press("Escape");
    await page.getByTestId("nav-menu").click();
    await page.getByTestId("nav-help").click();
    await expect(page.getByTestId("shortcut-help")).toBeVisible();
    await page.getByTestId("help-overlay").click({ position: { x: 8, y: 8 } });
    await expect(page.getByTestId("shortcut-help")).toHaveCount(0);

    // Desktop context (fine pointer, no touch): TCK-0100 shows the Search
    // field and ? in the header itself — no menu button. The parent
    // project emulates a phone, and contexts inherit its device options —
    // so the desktop regime is asserted EXPLICITLY here.
    const desktop = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      hasTouch: false,
      isMobile: false,
    });
    const page2 = await desktop.newPage();
    await page2.goto(`${p.base}/MOB`);
    await expect(page2.getByTestId("nav-palette")).toBeVisible();
    await expect(page2.getByTestId("nav-palette")).toContainText("Search");
    await expect(page2.getByTestId("nav-help")).toBeVisible();
    await expect(page2.getByTestId("nav-menu")).toBeHidden();
    await desktop.close();
  });

  test("kebab Move-to… completes a status change by tap (the touch move path)", async ({ page }) => {
    await page.goto(`${p.base}/MOB`);
    const kebab = page.locator(r('[data-id="MOB-0002"] [data-testid="card-menu-button"]'));
    // The kebab may sit in a horizontally-off-viewport lane: scroll it into
    // view and let the lane settle BEFORE opening — CardMenu closes on any
    // scroll while open (TCK-0045), so the automation's own auto-scroll
    // must not race the menu open. A real finger tap doesn't scroll.
    await kebab.scrollIntoViewIfNeeded();
    await nextFrames(page); // the scroll's events fire before the open
    await kebab.click();
    await page.getByTestId("card-menu-move").click();
    // MOB-0002 sits in idea; tap `todo` (the current status is disabled).
    await page.locator('[data-testid="card-menu-status"][data-status="todo"]').click();
    await expect(page.locator(r('[data-status="todo"] [data-id="MOB-0002"]'))).toBeVisible();
    await page.reload();
    await expect(page.locator(r('[data-status="todo"] [data-id="MOB-0002"]'))).toBeVisible();
    // State-neutral tail: back to idea through the same path.
    await kebab.scrollIntoViewIfNeeded();
    await nextFrames(page); // the scroll's events fire before the open
    await kebab.click();
    await page.getByTestId("card-menu-move").click();
    await page.locator('[data-testid="card-menu-status"][data-status="idea"]').click();
    await expect(page.locator(r('[data-status="idea"] [data-id="MOB-0002"]'))).toBeVisible();
  });

  test("stacked detail: the document leads; the edit-mode Save bar stays in the viewport", async ({
    page,
  }) => {
    await page.goto(r(`${p.base}/MOB/t/MOB-0001`));
    await expect(page.getByTestId("detail-title")).toHaveText("Mobile fixture one");

    // TCK-0090 (superseding TCK-0078 F8's metadata-first order): the
    // document renders ABOVE the sidebar on the stacked layout.
    const mainBox = await page.getByTestId("editor-tabs").boundingBox();
    const sideBox = await page.getByTestId("detail-sidebar").boundingBox();
    expect(mainBox).not.toBeNull();
    expect(sideBox).not.toBeNull();
    expect(mainBox!.y, "the document precedes metadata").toBeLessThan(sideBox!.y);

    // Edit mode: Save is visible without scrolling (the sticky bar, F8).
    await page.getByTestId("editor-edit").click();
    const save = await page.getByTestId("editor-save").boundingBox();
    expect(save).not.toBeNull();
    expect(save!.y).toBeGreaterThanOrEqual(0);
    expect(save!.y + save!.height).toBeLessThanOrEqual(845); // 844px viewport + 1px slack
    // Done (no edits) exits the editor cleanly — state-neutral.
    await page.getByTestId("editor-done").click();
    await expect(page.getByTestId("editor-split")).toHaveCount(0);
  });

  test("lane affordance on coarse pointers: snap + right-edge fade are present", async ({ page }) => {
    await page.goto(`${p.base}/MOB`);
    const lane = page.getByTestId("board").getByTestId("board-columns").first();
    await expect(lane).toBeVisible();
    const styles = await lane.evaluate((el) => {
      const parent = el.parentElement;
      return {
        snap: getComputedStyle(el).scrollSnapType,
        fade: parent ? getComputedStyle(parent, "::after").backgroundImage : "none",
      };
    });
    expect(styles.snap).toContain("x");
    expect(styles.fade).toContain("gradient");
  });
});

// TCK-hg07: a wide diagram, a wide image and a long remote placeholder
// all fit the phone column — no horizontal page scroll.
test.describe("mobile markdown media (spawned server, hermetic temp project)", () => {
  /** A solid `width`×`height` grayscale PNG (no image library needed). */
  function widePng(width: number, height: number): Buffer {
    const crcTable = Array.from({ length: 256 }, (_, n) => {
      let c = n;
      for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
      return c >>> 0;
    });
    const crc = (bytes: Buffer): number => {
      let c = 0xffffffff;
      for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff]! ^ (c >>> 8);
      return (c ^ 0xffffffff) >>> 0;
    };
    const chunk = (type: string, data: Buffer): Buffer => {
      const head = Buffer.alloc(4);
      head.writeUInt32BE(data.length);
      const body = Buffer.concat([Buffer.from(type, "ascii"), data]);
      const tail = Buffer.alloc(4);
      tail.writeUInt32BE(crc(body));
      return Buffer.concat([head, body, tail]);
    };
    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(width, 0);
    ihdr.writeUInt32BE(height, 4);
    ihdr[8] = 8; // bit depth
    ihdr[9] = 0; // grayscale
    const raw = Buffer.alloc((width + 1) * height, 0x80);
    for (let row = 0; row < height; row += 1) raw[row * (width + 1)] = 0; // filter: none
    return Buffer.concat([
      Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
      chunk("IHDR", ihdr),
      chunk("IDAT", deflateSync(raw)),
      chunk("IEND", Buffer.alloc(0)),
    ]);
  }

  const p = useProject("MMD", () => {
    writeFileSync(join(p.dir, "wide.png"), widePng(1600, 40));
    cli(["task", "new", "Wide media"]); // MMD-0001
    cli(["task", r("MMD-0001"), "asset", "add", join(p.dir, "wide.png")]);
    cli(["task", r("MMD-0001"), "desc", "set"], {
      input: [
        "# Wide media",
        "",
        "```mermaid",
        "graph LR",
        "  First-->Second-->Third-->Fourth-->Fifth-->Sixth-->Seventh-->Eighth",
        "```",
        "",
        "![wide](assets/wide.png)",
        "",
        "![far](https://a-very-long-remote-host-name.images.example.com/wide.png)",
        "",
      ].join("\n"),
    });
  });
  const { cli, r } = p;

  test("diagram, image and remote placeholder fit: no horizontal scroll", async ({ page }) => {
    await page.goto(r(`${p.base}/MMD/t/MMD-0001`));
    const diagram = page.locator('[data-testid="md-diagram"] img');
    await expect(diagram).toBeVisible();
    await expect.poll(() => diagram.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
    const image = page.locator('img.md-img[alt="wide"]');
    await image.scrollIntoViewIfNeeded();
    await expect.poll(() => image.evaluate((el) => (el as HTMLImageElement).naturalWidth)).toBe(1600);
    await expect(page.getByTestId("md-remote-img")).toBeVisible();
    await nextFrames(page);
    const overflow = await page.evaluate(() => ({
      scroll: document.documentElement.scrollWidth,
      client: document.documentElement.clientWidth,
    }));
    expect(overflow.scroll).toBeLessThanOrEqual(overflow.client);
    const widths = await page.evaluate(() =>
      [...document.querySelectorAll('.md-render img, .md-render .md-remote-img')].map((el) => ({
        right: el.getBoundingClientRect().right,
        viewport: document.documentElement.clientWidth,
      })),
    );
    for (const box of widths) expect(box.right).toBeLessThanOrEqual(box.viewport + 0.5);
  });
});

// TCK-7v8m: the full-page question view at phone width — a wide table in
// an option body scrolls inside its block, the page itself never scrolls
// sideways. TCK-paa6: the sticky bottom bar carries Decide and prev/next.
test.describe("mobile question page (spawned server, hermetic temp project)", () => {
  const p = useProject("MQP", () => {
    cli(["task", "new", "Question host"]); // MQP-0001
    const wide = Array.from({ length: 12 }, (_, i) => `col${i}`);
    const table = [
      `| ${wide.join(" | ")} |`,
      `| ${wide.map(() => "---").join(" | ")} |`,
      `| ${wide.map((c) => `${c}-a-rather-long-cell-value`).join(" | ")} |`,
    ].join("\n");
    cli(["task", r("MQP-0001"), "question", "add"], {
      input: [
        JSON.stringify({
          question: "Which layout for the wide table?",
          context: "The table below is far wider than a phone.",
          suggestions: [
            { text: "Scroll inside", detail: table, recommended: true },
            { text: "Wrap cells", detail: "```\n" + "x".repeat(300) + "\n```" },
          ],
          default: 1,
        }),
        JSON.stringify({ question: "Second question?", suggestions: [{ text: "yes" }] }),
      ].join("\n"),
    });
  });
  const { cli, r } = p;

  test("no horizontal scroll at 390px; the sticky bar decides and walks by tap", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 740 });
    await page.goto(`${p.base}/MQP/q`);
    // TCK-t8a2: at phone width the inbox is the list alone; a tap opens
    // the question page (the panel's phone layout).
    await expect(page.getByTestId("inbox-panel")).toHaveCount(0);
    await nextFrames(page);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
    const first = page.getByTestId("inbox-row").first();
    const qid = await first.getAttribute("data-qid");
    await first.tap();
    await expect(page).toHaveURL(`${p.base}/MQP/q/${qid}`);
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", qid!);
    await expect(page.getByTestId("q-top").getByTestId("q-open-ticket")).toHaveText("Ticket");
    await expect(page.locator('[data-testid="q-option"] table')).toBeVisible();
    await nextFrames(page);
    const overflow = await page.evaluate(() => ({
      scroll: document.documentElement.scrollWidth,
      client: document.documentElement.clientWidth,
    }));
    expect(overflow.scroll).toBeLessThanOrEqual(overflow.client);
    // The table scrolls inside its own block.
    const table = await page
      .locator('[data-testid="q-option"] table')
      .evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth }));
    expect(table.scroll).toBeGreaterThan(table.client);

    const bar = page.getByTestId("q-stickybar");
    await expect(bar).toBeVisible();
    await expect(page.getByTestId("q-decide")).toHaveCount(0); // the inline one moved into the bar
    await expect(page.getByTestId("q-nav-pos")).toHaveText("1 of 2");
    const decide = bar.getByTestId("q-decide-bar");
    await expect(decide).toBeDisabled();
    await expect(decide).toHaveText("Choose an option");
    await page.locator('[data-card="2"]').tap();
    await expect(decide).toBeEnabled();
    await expect(decide).toContainText("Decide: Wrap cells");
    await nextFrames(page);
    const stuck = await bar.evaluate((el) => getComputedStyle(el).position);
    expect(stuck).toBe("sticky");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
    await bar.getByTestId("q-nav-next").tap();
    await expect(page.getByTestId("q-question")).toContainText("Second question?");
    await expect(page.getByTestId("q-nav-pos")).toHaveText("2 of 2");
    await page.getByTestId("q-stickybar").getByTestId("q-nav-prev").tap();
    await expect(page.getByTestId("q-question")).toContainText("Which layout for the wide table?");
  });

  test("TCK-srfk: at 390px the panel's Ticket opens the drawer full screen; ✕ returns to the question", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 740 });
    await page.goto(`${p.base}/MQP/q`);
    const first = page.getByTestId("inbox-row").first();
    const qid = await first.getAttribute("data-qid");
    await first.tap();
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", qid!);
    await page.getByTestId("q-top").getByTestId("q-open-ticket").tap();
    const drawer = page.getByTestId("peek");
    await expect(drawer).toBeVisible();
    await expect(drawer.getByTestId("peek-from")).toContainText(`opened from ${qid}`);
    await nextFrames(page);
    const box = await drawer.boundingBox();
    expect(box).not.toBeNull();
    expect(box!.x).toBeLessThanOrEqual(0.5);
    expect(Math.round(box!.width)).toBe(390);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
    await drawer.getByTestId("peek-close").tap();
    await expect(drawer).toHaveCount(0);
    await expect(page.getByTestId("question-page")).toHaveAttribute("data-qid", qid!);
    expect(new URL(page.url()).searchParams.get("peek")).toBeNull();
  });

  test("TCK-srfk: at 800px the ticket page's side column stacks below the page", async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 900 });
    await page.goto(`${p.base}/MQP/t/${r("MQP-0001")}`);
    await expect(page.getByTestId("decide-banner")).toBeVisible();
    await page.getByTestId("decide-open").click();
    const column = page.getByTestId("decide-column");
    await expect(column.getByTestId("decision-panel")).toBeVisible();
    await nextFrames(page);
    const main = await page.locator(".decide-page").boundingBox();
    const col = await column.boundingBox();
    expect(col!.y).toBeGreaterThanOrEqual(main!.y + main!.height - 1);
    expect(Math.abs(col!.width - main!.width)).toBeLessThan(2);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
  });
});
