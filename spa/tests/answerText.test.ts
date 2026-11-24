// AnswerText (TCK-czk2) over jsdom: what a plain answer keeps (its lines, its
// literal HTML), the two forms' embeds, the viewer hand-off, and the quote
// rule's hook. The look itself (line boxes, quote marks) is measured in
// e2e/asset-embeds.spec.ts. QuestionOutcome's use of it is here too; the
// other hosts are in decisionPanel, questions and questionPage.test.ts.

import { flushSync } from "svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import AnswerText from "../src/components/AnswerText.svelte";
import QuestionOutcome from "../src/components/QuestionOutcome.svelte";
import type { AssetKind, AssetRow, QuestionView } from "../src/api/types.ts";
import { assetIndex, assetUrlMap } from "../src/lib/assetUrls.ts";
import { questionMarkdown } from "../src/lib/questions.ts";
import { mountInto } from "./helpers.ts";

const ID = "KITE-aaaa";
const FILES: Array<[string, AssetKind]> = [
  ["shot.png", "image"],
  ["data.json", "json"],
];
const ROWS: AssetRow[] = FILES.map(([filename, kind], i) => ({
  id: `a-000000${i}`,
  ticket: ID,
  filename,
  mime: "application/octet-stream",
  kind,
  size: 4300,
  sha256: String(i).repeat(64),
  caption: null,
  reference: "",
  version: 1,
  former_names: [],
  created_at: "2026-11-24T10:00:00Z",
  updated_at: "2026-11-24T10:00:00Z",
  deleted_at: null,
}));
const embeds = { assets: assetIndex(ROWS), assetUrls: assetUrlMap(ID, "KITE", ROWS) };

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const done of cleanup) done();
  cleanup = [];
});

function mount(props: { source: string } & Record<string, unknown>): HTMLElement {
  const harness = mountInto(AnswerText, { ...embeds, testid: "t", ...props } as never);
  cleanup.push(harness.destroy);
  flushSync();
  return harness.target.querySelector<HTMLElement>('[data-testid="t"]')!;
}

describe("AnswerText: plain text reads as typed", () => {
  it("keeps line breaks in one paragraph's text and blank lines as paragraphs", () => {
    for (const inline of [false, true]) {
      const text = mount({ source: "First line\nsecond line\n\nAnother", inline });
      expect([...text.querySelectorAll("p")].map((p) => p.textContent)).toEqual(["First line\nsecond line", "Another"]);
      const one = mount({ source: "First line\nsecond line", inline });
      expect(one.textContent?.trim()).toBe("First line\nsecond line");
    }
  });

  it("shows literal HTML as text, and no markup from it", () => {
    const text = mount({ source: 'Use <id>, not <img src=x onerror="alert(1)">' });
    expect(text.textContent?.trim()).toBe('Use <id>, not <img src=x onerror="alert(1)">');
    expect(text.querySelector("img, id")).toBeNull();
  });

  it("renders markdown: emphasis, code, a list", () => {
    const text = mount({ source: "Do **this**, `now`:\n\n- one\n- two" });
    expect(text.querySelector("strong")?.textContent).toBe("this");
    expect(text.querySelector("code")?.textContent).toBe("now");
    expect(text.querySelectorAll("li")).toHaveLength(2);
  });
});

describe("AnswerText: assets", () => {
  it("embeds an image and a card, and both open the host's viewer", () => {
    const onOpenAsset = vi.fn();
    const text = mount({ source: "Like this:\n\n![the shot](assets/shot.png)\n\n[the data](assets/data.json)", onOpenAsset });
    const img = text.querySelector<HTMLImageElement>("img.md-img")!;
    expect(img.getAttribute("src")).toBe(embeds.assetUrls.get("shot.png"));
    expect(text.textContent).not.toContain("![");
    img.click();
    text.querySelector<HTMLElement>('[data-testid="md-asset-card"]')!.click();
    expect(onOpenAsset.mock.calls).toEqual([["a-0000000"], ["a-0000001"]]);
  });

  it("inline: a chip, never a card; the image stays an image", () => {
    const onOpenAsset = vi.fn();
    const text = mount({ source: "[the data](assets/data.json)", inline: true, onOpenAsset });
    expect(text.querySelector('[data-testid="md-asset-card"]')).toBeNull();
    expect(text.querySelector("a.md-asset-chip")?.textContent).toBe("the data");
    expect(text.querySelector("p")).toBeNull(); // in the line
    const shot = mount({ source: "![the shot](assets/shot.png)", inline: true, onOpenAsset });
    shot.querySelector<HTMLElement>("img.md-img")!.click();
    expect(onOpenAsset).toHaveBeenCalledExactlyOnceWith("a-0000000");
  });
});

describe("QuestionOutcome: the answer", () => {
  const view = (partial: Partial<QuestionView>): QuestionView => ({
    id: "q-1",
    date: "2026-08-24T18:00:00Z",
    status: "answered",
    question: "Which?",
    suggestions: [{ text: "LRU", approved: false }],
    answer: { date: "2026-08-24T19:00:00Z", text: "See [the data](assets/data.json) and ![s](assets/shot.png)" },
    ...partial,
  });
  function outcome(partial: Partial<QuestionView> = {}): HTMLElement {
    const harness = mountInto(QuestionOutcome, { view: view(partial), ...embeds, compact: true } as never);
    cleanup.push(harness.destroy);
    flushSync();
    return harness.target;
  }

  it("a free answer and a note on a choice show the chip and the image", () => {
    const free = outcome().querySelector<HTMLElement>('[data-testid="q-outcome-answer"]')!;
    const note = outcome({ suggestions: [{ text: "LRU", approved: true }] }).querySelector<HTMLElement>(
      '[data-testid="q-outcome-note"]',
    )!;
    expect(note.textContent).toMatch(/^\s*note:\s+See the data and\s*$/);
    for (const el of [free, note]) {
      expect(el.querySelector("a.md-asset-chip")?.textContent).toBe("the data");
      expect(el.querySelector("img")?.getAttribute("src")).toBe(embeds.assetUrls.get("shot.png"));
    }
    expect(free.classList.contains("quoted")).toBe(true);
    expect(note.querySelector(".quoted")).toBeNull();
  });
});

describe("questionMarkdown", () => {
  it("names every text a surface renders, the answer and the clarify note included", () => {
    expect(
      questionMarkdown({
        id: "q-1",
        date: "d",
        status: "open",
        question: "q",
        context: "c",
        suggestions: [{ text: "s", detail: "d", approved: false }],
        answer: { date: "d", text: "a" },
        clarify: { note: "n", date: "d" },
      }),
    ).toEqual(["q", "c", "s", "d", "a", "n"]);
  });
});
