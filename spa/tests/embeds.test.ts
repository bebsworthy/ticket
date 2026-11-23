// Asset embeds (TCK-xfx1) over jsdom: render.ts's marking, the pass per kind
// and place (standalone, in a sentence, image syntax, an inline host), no
// text node ever, comment overlays, mermaid (mocked, as mermaid.test.ts) with
// its cache, delay, failures and abort, and the two hosts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import CommentableDoc from "../src/components/CommentableDoc.svelte";
import MarkdownView from "../src/components/MarkdownView.svelte";
import type { AssetKind, AssetRow, CommentView } from "../src/api/types.ts";
import { assetIndex, assetUrlMap } from "../src/lib/assetUrls.ts";
import { hydrateAssetEmbeds, resetEmbedCache, type EmbedOptions } from "../src/lib/markdown/embeds.ts";
import { resetDiagramCache } from "../src/lib/markdown/mermaid.ts";
import { renderDocument } from "../src/lib/markdown/render.ts";
import { RenderContext } from "../src/lib/markdown/anchor.ts";
import { applyOverlays } from "../src/lib/commentDoc.ts";
import { setThemeMode } from "../src/lib/theme.svelte.ts";
import { mountInto, settled } from "./helpers.ts";

const mermaid = vi.hoisted(() => ({ render: vi.fn() }));
vi.mock("mermaid", () => ({
  default: { initialize: () => undefined, render: (id: string, source: string) => mermaid.render(id, source) },
}));

const ID = "KITE-aaaa";

const FILES: Array<[string, AssetKind, string | null]> = [
  ["shot.png", "image", "the bug"],
  ["logo.svg", "svg", null],
  ["mock.html", "html", "Agreed mockup"],
  ["notes.md", "markdown", null],
  ["flow.mmd", "mermaid", "The flow"],
  ["data.json", "json", null],
  ["spec.pdf", "pdf", null],
  ["log.txt", "text", null],
  ["dump.xyz", "other", null],
  ["my notes (2).json", "json", null],
];

const ROWS: AssetRow[] = FILES.map(([filename, kind, caption], i) => ({
  id: `a-000000${i}`,
  ticket: ID,
  filename,
  mime: "application/octet-stream",
  kind,
  size: 4300,
  sha256: String(i).repeat(64),
  caption,
  reference: "",
  version: 1,
  former_names: filename === "data.json" ? ["old name.json"] : [],
  created_at: "2026-11-24T10:00:00Z",
  updated_at: "2026-11-24T10:00:00Z",
  deleted_at: null,
}));
const idOf = (filename: string): string => ROWS.find((row) => row.filename === filename)!.id;

const assets = assetIndex(ROWS);
const urls = assetUrlMap(ID, "KITE", ROWS);

let opened: string[];
let fetched: string[];
let answer: (url: string) => Response;

beforeEach(() => {
  resetEmbedCache();
  resetDiagramCache();
  mermaid.render.mockReset();
  mermaid.render.mockImplementation(async (_id: string, source: string) => {
    if (source.includes("broken")) throw new Error("Parse error on line 1:\nbroken\n^");
    return { svg: `<svg viewBox="0 0 120 40"><text>${source}</text></svg>` };
  });
  opened = [];
  fetched = [];
  answer = () => new Response("graph TD");
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: RequestInit) => {
      fetched.push(url);
      init?.signal?.throwIfAborted();
      return answer(url);
    }),
  );
  setThemeMode("light");
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

function render(source: string): HTMLElement {
  const { root } = renderDocument(source, document, { assetUrls: urls });
  document.body.append(root);
  return root;
}

const hydrate = (root: HTMLElement, extra: Partial<EmbedOptions> = {}): Promise<string[]> =>
  hydrateAssetEmbeds(root, { assets, urls, scheme: "light", onOpen: (aid) => opened.push(aid), ...extra });

const cards = (root: ParentNode): HTMLElement[] => [
  ...root.querySelectorAll<HTMLElement>('[data-testid="md-asset-card"]'),
];
const figures = (root: ParentNode): HTMLElement[] => [
  ...root.querySelectorAll<HTMLElement>('[data-testid="md-asset-diagram"]'),
];
const chips = (root: ParentNode): HTMLElement[] => [...root.querySelectorAll<HTMLElement>("a.md-asset-chip")];

function textNodes(root: Node): string[] {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const out: string[] = [];
  for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) out.push((node as Text).data);
  return out;
}

describe("render.ts marks what resolves to an asset", () => {
  it("links and images get the class and the decoded name", () => {
    const root = render(
      "[n](assets/my%20notes%20%282%29.json) ![s](assets/shot.png) [x](assets/gone.json) [w](https://example.com)",
    );
    const marked = [...root.querySelectorAll<HTMLElement>(".md-asset")];
    expect(marked.map((el) => [el.tagName, el.dataset.asset])).toEqual([
      ["A", "my notes (2).json"],
      ["IMG", "shot.png"],
    ]);
    expect(root.querySelector('a[href="assets/gone.json"]')?.className).toBe("");
  });

  it("a malformed escape in an image is a dangling reference, not an error", () => {
    const { root, warnings } = renderDocument("![s](assets/100%.png)", document, { assetUrls: urls });
    expect(root.querySelector("img")).toBeNull();
    expect(warnings).toEqual(["unresolved asset reference skipped: assets/100%.png"]);
  });
});

describe("a link alone in its paragraph embeds", () => {
  it.each(["html", "markdown", "json", "pdf", "text", "other"] as const)("%s: a card after the paragraph", async (kind) => {
    const row = ROWS.find((candidate) => candidate.kind === kind)!;
    const root = render(`Before\n\n[label](assets/${row.filename})\n\nAfter`);
    expect(await hydrate(root)).toEqual([]);
    const [card] = cards(root);
    expect(card?.previousElementSibling?.textContent).toBe("label");
    expect(card?.dataset).toMatchObject({ asset: row.filename, kind });
    expect(card?.getAttribute("aria-label")).toContain(`Open ${row.filename}`);
    expect(card?.querySelector<HTMLElement>(".md-asset-name")?.dataset.label).toBe(row.filename);
    expect(card?.querySelector<HTMLElement>(".md-asset-caption")?.dataset.label).toBe(row.caption ?? undefined);
    expect(card?.querySelector<HTMLElement>(".md-asset-meta")?.dataset.label).toMatch(/ · 4\.2 KiB$/);
    expect(chips(root)).toEqual([]);
    expect(root.querySelector("iframe")).toBeNull();
    card?.click();
    expect(opened).toEqual([row.id]);
  });

  it("image and SVG: an image after the paragraph", async () => {
    const root = render("[a](assets/shot.png)\n\n[b](assets/logo.svg)");
    await hydrate(root);
    const images = [...root.querySelectorAll<HTMLImageElement>("p + img.md-img.md-embed")];
    expect(images.map((img) => [img.alt, img.getAttribute("src")])).toEqual([
      ["the bug", urls.get("shot.png")],
      ["logo.svg", urls.get("logo.svg")],
    ]);
    images[1]!.click();
    expect(opened).toEqual([idOf("logo.svg")]);
  });

  it("mermaid: a diagram after the paragraph, opening at the asset", async () => {
    const root = render("[flow](assets/flow.mmd)\n\nAfter");
    expect(await hydrate(root)).toEqual([]);
    const [figure] = figures(root);
    expect(figure?.previousElementSibling?.textContent).toBe("flow");
    expect(figure?.classList.contains("md-diagram")).toBe(true);
    const img = figure?.querySelector("img");
    expect(img?.alt).toBe("The flow");
    expect(decodeURIComponent(img?.getAttribute("src") ?? "")).toContain("graph TD");
    img?.click();
    expect(opened).toEqual([idOf("flow.mmd")]);
    expect(fetched).toEqual([urls.get("flow.mmd")]);
  });

  it("in a list item, beside blank text, and under its former name", async () => {
    const root = render("- [a](assets/data.json)\n- text\n\n[b](assets/old%20name.json)");
    await hydrate(root);
    expect(cards(root).map((card) => [card.parentElement?.tagName, card.dataset.asset])).toEqual([
      ["LI", "data.json"],
      ["DIV", "old name.json"],
    ]);
    cards(root)[1]!.click();
    expect(opened).toEqual([idOf("data.json")]);
  });

  it("a name with spaces and parentheses", async () => {
    const root = render("[my notes](assets/my%20notes%20%282%29.json)");
    await hydrate(root);
    expect(cards(root)[0]?.dataset.asset).toBe("my notes (2).json");
  });

  it("emphasis around the link is not alone; a dangling one stays as it is", async () => {
    const root = render("**[a](assets/data.json)**\n\n[b](assets/gone.json)");
    await hydrate(root, { assets: assetIndex(ROWS.slice(0, 6)) });
    expect(cards(root)).toEqual([]);
    expect(chips(root).map((link) => link.textContent)).toEqual(["a"]);
  });
});

describe("a link in a sentence is a link with a chip", () => {
  it.each(FILES.map(([filename, kind]) => [kind, filename]))("%s (%s)", async (kind, filename) => {
    const root = render(`See [the file](assets/${encodeURIComponent(filename)}) first.`);
    await hydrate(root);
    const [link] = chips(root);
    expect(link?.getAttribute("href")).toBe(urls.get(filename));
    expect(link?.getAttribute("target")).toBe("_blank");
    expect(link?.dataset.kind).toBe(kind);
    expect(link?.dataset.short).toMatch(/^[A-Z]{2,5}$/);
    expect(cards(root)).toEqual([]);
    expect(figures(root)).toEqual([]);
    expect(root.querySelector("img")).toBeNull();
    link?.click(); // its own link, never the viewer
    expect(opened).toEqual([]);
  });

  it("headings and table cells too", async () => {
    const root = render("# [a](assets/data.json)\n\n| x |\n| - |\n| [b](assets/flow.mmd) |");
    await hydrate(root);
    expect(chips(root).map((link) => link.textContent)).toEqual(["a", "b"]);
    expect(fetched).toEqual([]);
  });
});

describe("image syntax always embeds", () => {
  it("an image stays in its place and opens the viewer", async () => {
    const root = render("See ![s](assets/shot.png) here");
    await hydrate(root);
    const img = root.querySelector<HTMLImageElement>("p > img.md-img.md-asset");
    img?.click();
    expect(opened).toEqual([idOf("shot.png")]);
  });

  it("another kind gives way to its embed, in order, without a broken image", async () => {
    const root = render("![m](assets/mock.html)\n\nSee ![f](assets/flow.mmd) and ![d](assets/data.json).");
    await hydrate(root);
    expect(root.querySelector("p img")).toBeNull();
    const [first, second] = root.querySelectorAll("p");
    expect(first?.classList.contains("md-embed-host")).toBe(true); // nothing left in it
    expect(second?.textContent).toBe("See  and .");
    const order = [...root.children].map((el) => el.getAttribute("data-asset") ?? el.tagName);
    expect(order).toEqual(["P", "mock.html", "P", "flow.mmd", "data.json"]);
  });

  it("an image inside a link stays the link's", async () => {
    const root = render("[![s](assets/shot.png)](https://example.com)");
    await hydrate(root);
    root.querySelector("img")?.click();
    expect(opened).toEqual([]);
  });
});

describe("an inline host", () => {
  it("gets chips, never cards or diagrams", async () => {
    const root = render("[alone](assets/mock.html)\n\n![f](assets/flow.mmd)\n\n![s](assets/shot.png)");
    await hydrate(root, { inline: true });
    expect(cards(root)).toEqual([]);
    expect(figures(root)).toEqual([]);
    expect(fetched).toEqual([]);
    expect(chips(root).map((link) => [link.dataset.asset, link.textContent, link.dataset.label])).toEqual([
      ["mock.html", "alone", undefined],
      ["flow.mmd", "", "The flow"],
    ]);
    expect(root.querySelector("img.md-img")).not.toBeNull();
  });
});

describe("the tracked tree", () => {
  const SOURCE = FILES.map(([filename]) => `[link to ${filename}](assets/${encodeURIComponent(filename)})`).join("\n\n");

  it("gains no text node, and the leaf map still reads the source", async () => {
    const { root, doc, leaves, warnings } = renderDocument(SOURCE, document, { assetUrls: urls });
    document.body.append(root);
    const before = textNodes(root);
    await hydrate(root);
    expect(textNodes(root)).toEqual(before);
    expect(warnings).toEqual([]);
    expect(cards(root).length).toBe(7);

    const ctx = new RenderContext(doc, leaves);
    const link = root.querySelector('a[data-asset="data.json"]')!.firstChild as Text;
    const range = document.createRange();
    range.setStart(link, 0);
    range.setEnd(link, link.data.length);
    expect(ctx.selectionToAnchor(range).src_text).toContain("link to data.json");
  });

  it("a comment over a link's text leaves it standing alone", async () => {
    const source = "[the data file](assets/data.json)";
    const { root, doc, leaves } = renderDocument(source, document, { assetUrls: urls });
    document.body.append(root);
    const at = (text: string): string => `L1-C${source.indexOf(text) + 1}`;
    applyOverlays(new RenderContext(doc, leaves), document, [
      {
        id: "c-1",
        target: "desc",
        from: at("data"),
        to: at("data").replace(/\d+$/, (n) => String(Number(n) + 4)),
        src_text: "data",
        text: "x",
        status: "open",
        drifted: false,
        deleted_at: null,
        date: "2026-11-24T10:00:00Z",
      } as unknown as CommentView,
    ]);
    expect(root.querySelector("mark.cmt-mark")?.textContent).toContain("data");
    expect(root.querySelector("sup.cmt-marker")).not.toBeNull();
    await hydrate(root);
    expect(cards(root).length).toBe(1);
    expect(chips(root)).toEqual([]);
  });

  it("a comment over a whole link leaves it standing alone", async () => {
    const root = render("[the data file](assets/data.json)");
    const link = root.querySelector("a")!;
    const mark = document.createElement("mark");
    mark.className = "cmt-mark";
    const marker = document.createElement("sup");
    marker.className = "cmt-marker";
    marker.textContent = "💬";
    link.replaceWith(mark);
    mark.append(link, marker);
    await hydrate(root);
    expect(cards(root).length).toBe(1);
  });
});

describe("mermaid sources", () => {
  it("one fetch per content, however often the host re-renders", async () => {
    for (let i = 0; i < 3; i += 1) await hydrate(render("[flow](assets/flow.mmd)"));
    expect(fetched.length).toBe(1);
    expect(mermaid.render).toHaveBeenCalledTimes(1);
    // New bytes, new fetch.
    const replaced = assetIndex(ROWS.map((row) => ({ ...row, sha256: "f".repeat(64) })));
    await hydrate(render("[flow](assets/flow.mmd)"), { assets: replaced });
    expect(fetched.length).toBe(2);
  });

  it("an invalid diagram falls back to the card, with a warning", async () => {
    answer = () => new Response("broken");
    const root = render("[flow](assets/flow.mmd)");
    expect(await hydrate(root)).toEqual(["mermaid: flow.mmd: Parse error on line 1:"]);
    expect(cards(root).map((card) => card.dataset.asset)).toEqual(["flow.mmd"]);
  });

  it.each([
    ["too long", () => new Response("x".repeat(50_001))],
    ["not text", () => new Response(new Uint8Array([0, 1, 2]))],
    ["unreachable", () => new Response("", { status: 500 })],
  ])("%s: the card, quietly", async (_name, reply) => {
    answer = reply;
    const root = render("[flow](assets/flow.mmd)");
    expect(await hydrate(root)).toEqual([]);
    expect(cards(root).length).toBe(1);
    expect(mermaid.render).not.toHaveBeenCalled();
  });

  it("an aborted pass stops touching the DOM", async () => {
    const pass = new AbortController();
    const root = render("[flow](assets/flow.mmd)\n\n[data](assets/data.json)");
    const done = hydrate(root, { signal: pass.signal });
    expect(cards(root).length).toBe(1); // the rest is there at once
    pass.abort();
    await done;
    expect(figures(root)).toEqual([]);
    expect(cards(root).length).toBe(1);
  });

  it("a pass aborted while its diagram renders places nothing", async () => {
    const pass = new AbortController();
    mermaid.render.mockImplementationOnce(async () => {
      pass.abort();
      return { svg: "<svg></svg>" };
    });
    const root = render("[flow](assets/flow.mmd)");
    await hydrate(root, { signal: pass.signal });
    expect(mermaid.render).toHaveBeenCalledOnce();
    expect([...figures(root), ...cards(root)]).toEqual([]);
  });

  it("the typing debounce: a new source waits, a known one does not", async () => {
    vi.useFakeTimers();
    const first = render("[flow](assets/flow.mmd)");
    const done = hydrate(first, { delayMs: 300 });
    await vi.advanceTimersByTimeAsync(299);
    expect(fetched).toEqual([]);
    await vi.advanceTimersByTimeAsync(1);
    await done;
    expect(figures(first).length).toBe(1);

    const again = render("[flow](assets/flow.mmd)");
    await hydrate(again, { delayMs: 300 }); // no timer to advance
    expect(figures(again).length).toBe(1);
  });
});

describe("the hosts", () => {
  it("MarkdownView embeds with `assets`, and leaves the lightbox to other images", async () => {
    const view = mountInto(MarkdownView, {
      source: "[data](assets/data.json)\n\n![s](assets/shot.png)\n\n![o](/other.png)",
      assetUrls: urls,
      assets,
      onOpenAsset: (aid: string) => void opened.push(aid),
    });
    cards(view.target)[0]!.click();
    view.target.querySelector<HTMLElement>("img.md-asset")!.click();
    flushSync();
    expect(opened).toEqual([idOf("data.json"), idOf("shot.png")]);
    expect(document.querySelector('[data-testid="md-lightbox"]')).toBeNull();
    view.target.querySelector<HTMLElement>('img[src="/other.png"]')!.click();
    flushSync();
    expect(document.querySelector('[data-testid="md-lightbox"]')).not.toBeNull();
    view.destroy();
  });

  it("MarkdownView without `assets` renders as before", () => {
    const view = mountInto(MarkdownView, { source: "[data](assets/data.json)", assetUrls: urls });
    expect(cards(view.target)).toEqual([]);
    expect(chips(view.target)).toEqual([]);
    view.destroy();
  });

  it("CommentableDoc embeds over its overlays, and joins the warnings", async () => {
    answer = () => new Response("broken");
    const view = mountInto(CommentableDoc, {
      id: ID,
      code: "KITE",
      target: "desc" as const,
      content: "[data](assets/data.json)\n\n[flow](assets/flow.mmd)\n",
      assetUrls: urls,
      assets,
      onOpenAsset: (aid: string) => void opened.push(aid),
    });
    cards(view.target)[0]!.click();
    expect(opened).toEqual([idOf("data.json")]);
    await settled(() =>
      expect(view.target.querySelector('[data-testid="md-warnings"]')?.textContent).toContain("mermaid: flow.mmd"),
    );
    view.destroy();
  });
});
