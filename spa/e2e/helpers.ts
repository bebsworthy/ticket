// Shared e2e page helpers (TCK-wjqn): the DOM-level moves several specs
// make — a scripted text selection in the commentable preview, a real
// pointer drag between board columns, the data-attribute locators the
// board speaks (`data-status` columns, `data-id` cards) — and a node-side
// SSE probe. The attribute selectors live HERE so the specs built on them
// stay selector-free (getByTestId + these helpers).

import { expect, type Locator, type Page } from "@playwright/test";

/** A board column by its status (`board-column[data-status]`). */
export function column(page: Page, status: string): Locator {
  return page.getByTestId("board-column").and(page.locator(`[data-status="${status}"]`));
}

/** A ticket card by its (real) id, anywhere on the page or under `within`. */
export function card(scope: Page | Locator, id: string): Locator {
  return scope.getByTestId("ticket-card").and(scope.locator(`[data-id="${id}"]`));
}

/** A palette result row by the ticket id it jumps to. */
export function paletteResult(page: Page, id: string): Locator {
  return page.getByTestId("palette-result").and(page.locator(`[data-id="${id}"]`));
}

/** A question card on the detail page by its (real) question id. */
export function questionCard(page: Page, qid: string): Locator {
  return page.getByTestId("question-card").and(page.locator(`[data-qid="${qid}"]`));
}

/** Script a real DOM selection over `needle` inside the commentable
 * preview (read view first, then the split preview — TCK-0035 D4: the
 * same CommentableDoc hosts both) and fire `selectionchange`. Waits for
 * the text: a page just opened has not rendered it yet. */
export function selectInPreview(page: Page, needle: string): Promise<void> {
  return selectIn(page, ['[data-testid="editor-read"]', '[data-testid="editor-preview"]'], needle);
}

/** The same in the project document on the page (TCK-qg4r). */
export function selectInDocument(page: Page, needle: string): Promise<void> {
  return selectIn(page, ['[data-testid="docs-document"]'], needle);
}

async function selectIn(page: Page, places: string[], needle: string): Promise<void> {
  const hosts = places.map((place) => `${place} .cdoc-host`);
  await expect(page.locator(hosts.join(", "))).toContainText(needle);
  await page.evaluate(([hosts, needle]) => {
    const host = hosts.map((each) => document.querySelector(each)).find((found) => found);
    if (!host) throw new Error("no preview host");
    const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
    let node: Node | null = null;
    while ((node = walker.nextNode())) {
      if ((node as Text).data.includes(needle)) break;
    }
    if (!node || !(node as Text).data.includes(needle)) throw new Error(`needle not rendered: ${needle}`);
    const start = (node as Text).data.indexOf(needle);
    const range = document.createRange();
    range.setStart(node, start);
    range.setEnd(node, start + needle.length);
    const sel = window.getSelection();
    sel?.removeAllRanges();
    sel?.addRange(range);
    document.dispatchEvent(new Event("selectionchange"));
  }, [hosts, needle] as const);
}

/** Pointer-drag `from` onto `to`: press at the card's center, then move
 * to `to`'s horizontal center, `dy` px below its top, and release. Steps
 * matter: the DnD threshold is 5px and the ghost follows the pointer via
 * elementFromPoint — one hop per frame like a real drag. */
export async function dragTo(page: Page, from: Locator, to: Locator, dy = 24): Promise<void> {
  await expect(from).toBeVisible();
  const a = await from.boundingBox();
  const b = await to.boundingBox();
  if (!a || !b) throw new Error("missing drag source or target box");
  await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2, b.y + dy, { steps: 12 });
  await page.mouse.up();
}

/** A node-side subscriber on `<base>/api/projects/<code>/events`: resolves
 * once the server's `hello` arrived (the subscription is live), then
 * `next(type)` resolves with the first later frame of that event type.
 * The positive sync point behind "an event fired and nobody else saw
 * it": the server broadcast it to every live stream at that moment. */
export async function sseProbe(
  base: string,
  code: string,
): Promise<{ next(type: string): Promise<string>; close(): void }> {
  const controller = new AbortController();
  const response = await fetch(`${base}/api/projects/${code}/events`, { signal: controller.signal });
  if (!response.ok || !response.body) throw new Error(`no event stream for ${code} (${response.status})`);
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  const frame = async (type: string): Promise<string> => {
    for (;;) {
      const boundary = buffer.indexOf("\n\n");
      if (boundary !== -1) {
        const raw = buffer.slice(0, boundary);
        buffer = buffer.slice(boundary + 2);
        if (raw.split("\n").some((line) => line === `event: ${type}` || line === `event:${type}`)) return raw;
        continue;
      }
      const { done, value } = await reader.read();
      if (done) throw new Error(`${code} event stream ended before a ${type} frame`);
      buffer += decoder.decode(value, { stream: true }).replace(/\r\n/g, "\n");
    }
  };
  await frame("hello");
  return { next: frame, close: () => controller.abort() };
}

/** The project menu (TCK-f5at): the row of `code`, or All questions. */
export async function switchProject(page: Page, to: string | { all: true }): Promise<void> {
  await page.getByTestId("project-switcher").click();
  if (typeof to === "string") await page.locator(`[data-testid="project-item"][data-code="${to}"]`).click();
  else await page.getByTestId("project-item-all").click();
}

/** The project the shell is on (null: none). */
export async function expectProject(page: Page, code: string): Promise<void> {
  await expect(page.getByTestId("project-switcher")).toHaveAttribute("data-code", code);
}

/** The sidebar's color theme menu. */
export async function pickTheme(page: Page, mode: "system" | "light" | "dark"): Promise<void> {
  await page.getByTestId("theme-toggle").click();
  await page.getByTestId(`theme-mode-${mode}`).click();
  await expect(page.getByTestId("theme-menu")).toHaveCount(0);
}

/** Answer the app's leave question (TCK-hr1p), which must be `question`
 * when given. */
export async function answerLeave(page: Page, answer: "stay" | "leave", question?: string): Promise<void> {
  const dialog = page.getByTestId("leave-dialog");
  await expect(dialog).toBeVisible();
  if (question !== undefined) await expect(dialog.getByTestId("leave-question")).toHaveText(question);
  await dialog.getByTestId(`leave-${answer}`).click();
  await expect(dialog).toHaveCount(0);
}
