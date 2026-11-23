// Mermaid diagrams + markdown media (TCK-hg07) over jsdom. `mermaid`
// itself is mocked (the real package needs layout jsdom lacks); the
// browser leg (e2e/markdown.spec.ts) renders real diagrams. Covered here:
// the post-render pass (success, error, cache hit, abort, theme), the
// fence keeping its tracked leaf + selection mapping, the image
// attributes, the remote click-to-load placeholder and the lightbox.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import MarkdownView from "../src/components/MarkdownView.svelte";
import CommentableDoc from "../src/components/CommentableDoc.svelte";
import { renderDocument } from "../src/lib/markdown/render.ts";
import { RenderContext } from "../src/lib/markdown/anchor.ts";
import {
  diagramDataUrl,
  hydrateDiagrams,
  RENDER_ABORTED,
  renderDiagram,
  resetDiagramCache,
  sizedSvg,
} from "../src/lib/markdown/mermaid.ts";
import { setThemeMode } from "../src/lib/theme.svelte.ts";
import { assetUrlMap, mentionsAssets } from "../src/lib/assetUrls.ts";
import { mountInto } from "./helpers.ts";

const mock = vi.hoisted(() => ({
  initialize: vi.fn(),
  render: vi.fn(),
  themes: [] as string[],
}));

vi.mock("mermaid", () => ({
  default: {
    initialize: (config: { theme?: string }) => {
      mock.themes.push(config.theme ?? "");
      mock.initialize(config);
    },
    render: (id: string, source: string) => mock.render(id, source),
  },
}));

const SVG = (label: string): string =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="100%" style="max-width: 120px;" viewBox="0 0 120 40"><text>${label}</text></svg>`;

beforeEach(() => {
  resetDiagramCache();
  mock.initialize.mockReset();
  mock.render.mockReset();
  mock.themes.length = 0;
  mock.render.mockImplementation(async (_id: string, source: string) => {
    if (source.includes("broken")) throw new Error("Parse error on line 1:\nbroken\n^");
    return { svg: SVG(source.trim().split("\n")[0] ?? "") };
  });
  setThemeMode("light");
});

afterEach(() => {
  document.body.replaceChildren();
});

const FENCE = ["Intro paragraph.", "", "```mermaid", "graph TD", "  A-->B", "```", "", "Tail."].join("\n");

function rendered(source: string): HTMLElement {
  const { root } = renderDocument(source, document);
  document.body.appendChild(root);
  return root;
}

const decodedSvg = (img: HTMLImageElement | null | undefined): string =>
  decodeURIComponent((img?.getAttribute("src") ?? "").replace(/^data:image\/svg\+xml;charset=utf-8,/, ""));

describe("hydrateDiagrams", () => {
  it("puts a figure with a data-URL <img> before the fence and collapses the source", async () => {
    const root = rendered(FENCE);
    const warnings = await hydrateDiagrams(root, { scheme: "light" });
    expect(warnings).toEqual([]);
    const figure = root.querySelector('figure.md-diagram[data-testid="md-diagram"]');
    expect(figure).not.toBeNull();
    const img = figure?.querySelector("img");
    expect(img?.alt).toBe("diagram");
    expect(img?.getAttribute("src")).toMatch(/^data:image\/svg\+xml;charset=utf-8,/);
    // The intrinsic size comes from the viewBox (an <img> cannot resolve 100%).
    expect(decodedSvg(img)).toContain('width="120" height="40"');
    expect(decodedSvg(img)).not.toContain("100%");
    const pre = root.querySelector("pre");
    expect(figure?.nextElementSibling).toBe(pre);
    expect(pre?.classList.contains("md-diagram-source")).toBe(true);
    // No text node was added: the root's text is exactly the source text.
    expect(root.textContent).toBe("Intro paragraph.graph TD\n  A-->BTail.");
    expect(mock.initialize).toHaveBeenCalledWith(
      expect.objectContaining({ securityLevel: "strict", theme: "default", htmlLabels: false, startOnLoad: false }),
    );
  });

  it("the toggle reveals the source (aria state, no text label)", async () => {
    const root = rendered(FENCE);
    await hydrateDiagrams(root, { scheme: "light" });
    const toggle = root.querySelector<HTMLButtonElement>('[data-testid="md-diagram-toggle"]')!;
    expect(toggle.textContent).toBe("");
    expect(toggle.getAttribute("aria-label")).toBe("Show diagram source");
    toggle.click();
    expect(root.querySelector("pre")?.classList.contains("md-diagram-source-open")).toBe(true);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
  });

  it("an invalid diagram keeps its source visible and returns a warning", async () => {
    const root = rendered("```mermaid\nbroken\n```");
    const warnings = await hydrateDiagrams(root, { scheme: "light" });
    expect(warnings).toEqual(["mermaid: Parse error on line 1:"]);
    expect(root.querySelector("figure")).toBeNull();
    expect(root.querySelector("pre")?.classList.contains("md-diagram-source")).toBe(false);
  });

  it("a page without a fence never loads or calls mermaid", async () => {
    const root = rendered("# just prose\n\n```js\nlet x = 1;\n```");
    expect(await hydrateDiagrams(root, { scheme: "light" })).toEqual([]);
    expect(mock.initialize).not.toHaveBeenCalled();
    expect(mock.render).not.toHaveBeenCalled();
  });

  it("caches per scheme + source: a re-run renders nothing new; a theme switch renders once", async () => {
    await hydrateDiagrams(rendered(FENCE), { scheme: "light" });
    await hydrateDiagrams(rendered(FENCE), { scheme: "light" });
    expect(mock.render).toHaveBeenCalledTimes(1);
    await hydrateDiagrams(rendered(FENCE), { scheme: "dark" });
    expect(mock.render).toHaveBeenCalledTimes(2);
    expect(mock.themes).toEqual(["default", "dark"]);
    // Errors are cached too.
    await hydrateDiagrams(rendered("```mermaid\nbroken\n```"), { scheme: "light" });
    await hydrateDiagrams(rendered("```mermaid\nbroken\n```"), { scheme: "light" });
    expect(mock.render).toHaveBeenCalledTimes(3);
  });

  it("renderDiagram (TCK-97s7) shares the cache with hydrateDiagrams", async () => {
    const first = await renderDiagram("graph TD\n  A-->B", { scheme: "light" });
    expect("svg" in first && first.svg).toContain('width="120" height="40"');
    expect(diagramDataUrl("<svg/>")).toBe("data:image/svg+xml;charset=utf-8,%3Csvg%2F%3E");
    // The fence's source is the same string: a cache hit, no new render.
    await hydrateDiagrams(rendered(FENCE), { scheme: "light" });
    expect(mock.render).toHaveBeenCalledTimes(1);
    expect(await renderDiagram("broken", { scheme: "dark" })).toEqual({ error: "Parse error on line 1:" });
    const pass = new AbortController();
    pass.abort();
    expect(await renderDiagram("graph LR\n  X-->Y", { scheme: "light", signal: pass.signal })).toEqual({
      error: RENDER_ABORTED,
    });
    expect(mock.render).toHaveBeenCalledTimes(2);
  });

  it("an aborted pass touches nothing", async () => {
    const root = rendered(FENCE);
    const pass = new AbortController();
    const pending = hydrateDiagrams(root, { scheme: "light", signal: pass.signal });
    pass.abort();
    await pending;
    expect(root.querySelector("figure")).toBeNull();
  });

  it("renders one at a time (mermaid is not re-entrant)", async () => {
    let active = 0;
    let peak = 0;
    mock.render.mockImplementation(async (_id: string, source: string) => {
      active += 1;
      peak = Math.max(peak, active);
      await new Promise((resolve) => setTimeout(resolve, 5));
      active -= 1;
      return { svg: SVG(source) };
    });
    const a = rendered("```mermaid\ngraph A\n```\n\n```mermaid\ngraph B\n```");
    const b = rendered("```mermaid\ngraph C\n```");
    await Promise.all([hydrateDiagrams(a, { scheme: "light" }), hydrateDiagrams(b, { scheme: "light" })]);
    expect(peak).toBe(1);
    expect(a.querySelectorAll("figure")).toHaveLength(2);
    expect(b.querySelectorAll("figure")).toHaveLength(1);
  });

  it("reads the fence source without a comment marker's glyph; a commented source starts open", async () => {
    const root = rendered(FENCE);
    const code = root.querySelector("code")!;
    const mark = document.createElement("mark");
    mark.dataset.commentId = "c-1";
    const marker = document.createElement("sup");
    marker.className = "cmt-marker";
    marker.dataset.commentId = "c-1";
    marker.textContent = "💬";
    mark.append(code.firstChild!, marker);
    code.append(mark);
    await hydrateDiagrams(root, { scheme: "light" });
    expect(mock.render).toHaveBeenCalledWith(expect.any(String), "graph TD\n  A-->B");
    expect(root.querySelector("pre")?.classList.contains("md-diagram-source-open")).toBe(true);
  });

  it("sizedSvg leaves an SVG without a viewBox alone", () => {
    expect(sizedSvg('<svg width="10"></svg>')).toBe('<svg width="10"></svg>');
  });
});

describe("a mermaid fence stays a tracked leaf", () => {
  it("keeps its leaf, and a selection inside the hydrated source still maps to the source span", async () => {
    const result = renderDocument(FENCE, document);
    document.body.appendChild(result.root);
    const ctx = new RenderContext(result.doc, result.leaves);
    await hydrateDiagrams(result.root, { scheme: "light" });
    expect(result.warnings).toEqual([]);
    const leaf = result.leaves.find((l) => l.node.data.includes("A-->B"))!;
    expect(leaf.node.parentElement?.className).toBe("language-mermaid");
    const range = document.createRange();
    const at = leaf.node.data.indexOf("A-->B");
    range.setStart(leaf.node, at);
    range.setEnd(leaf.node, at + "A-->B".length);
    const span = ctx.selectionToAnchor(range);
    expect(span.src_text).toBe("A-->B");
    expect(span.from).toBe("L5-C3");
  });
});

describe("MarkdownView + CommentableDoc run the pass", () => {
  it("MarkdownView hydrates, joins render warnings, and re-themes on a theme switch", async () => {
    const { target, destroy } = mountInto(MarkdownView, {
      source: `${FENCE}\n\n\`\`\`mermaid\nbroken\n\`\`\``,
    });
    await vi.waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="md-diagram"]')) throw new Error("no diagram");
      if (!target.querySelector('[data-testid="md-warnings"]')) throw new Error("no warning");
    });
    expect(target.querySelector('[data-testid="md-warnings"]')?.textContent).toContain("mermaid: Parse error");
    expect(mock.themes.at(-1)).toBe("default");
    setThemeMode("dark");
    await vi.waitFor(() => {
      flushSync();
      if (mock.themes.at(-1) !== "dark") throw new Error("not re-themed");
      if (!target.querySelector('[data-testid="md-diagram"]')) throw new Error("no diagram");
    });
    destroy();
  });

  it("CommentableDoc hydrates after its overlays", async () => {
    const { target, destroy } = mountInto(CommentableDoc, { id: "T-1", target: "desc", content: FENCE });
    await vi.waitFor(() => {
      flushSync();
      if (!target.querySelector('[data-testid="md-diagram"]')) throw new Error("no diagram");
    });
    destroy();
  });
});

describe("markdown images (TCK-hg07)", () => {
  it("every <img> is md-img, lazy, async and no-referrer", () => {
    const { root } = renderDocument("![shot](img/a.png)", document);
    const img = root.querySelector("img")!;
    expect(img.className).toBe("md-img");
    expect(img.getAttribute("loading")).toBe("lazy");
    expect(img.getAttribute("decoding")).toBe("async");
    expect(img.getAttribute("referrerpolicy")).toBe("no-referrer");
  });

  it("a remote image is a click-to-load placeholder with no text node; the click swaps in the img", () => {
    const { root, leaves } = renderDocument("See ![chart](https://cdn.example.com/c.png) here.", document);
    expect(root.querySelector("img")).toBeNull();
    const button = root.querySelector<HTMLButtonElement>("button.md-remote-img")!;
    expect(button.dataset.host).toBe("cdn.example.com");
    expect(button.textContent).toBe("");
    expect(button.getAttribute("aria-label")).toBe("Load image from cdn.example.com: chart");
    expect(leaves.map((l) => l.node.data).join("")).toBe("See  here.");
    button.click();
    const img = root.querySelector("img")!;
    expect(img.getAttribute("src")).toBe("https://cdn.example.com/c.png");
    expect(img.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(root.querySelector("button.md-remote-img")).toBeNull();
    // Consent holds for the session: a re-render shows the image directly.
    const again = renderDocument("![chart](https://cdn.example.com/c.png)", document).root;
    expect(again.querySelector("img")?.getAttribute("src")).toBe("https://cdn.example.com/c.png");
    expect(renderDocument("![x](https://cdn.example.com/other.png)", document).root.querySelector("img")).toBeNull();
  });

  it("protocol-relative images are remote too; relative and asset images load as before", () => {
    const { root } = renderDocument("![a](//x.example/a.png) ![b](b.png) ![c](assets/c.png)", document, {
      assetUrls: assetUrlMap("T-1", "KITE", [
        {
          id: "a-000001",
          ticket: "T-1",
          filename: "c.png",
          mime: "image/png",
          kind: "image",
          size: 1,
          sha256: "0c1d2e3f".padEnd(64, "0"),
          caption: null,
          reference: "![c.png](assets/c.png)",
          version: 1,
          former_names: [],
          created_at: "",
          updated_at: "",
          deleted_at: null,
        },
      ]),
    });
    expect(root.querySelector("button.md-remote-img")?.getAttribute("data-host")).toBe("x.example");
    const srcs = [...root.querySelectorAll("img")].map((img) => img.getAttribute("src"));
    expect(srcs).toEqual(["b.png", "/api/projects/KITE/tasks/T-1/assets/a-000001?v=0c1d2e3f"]);
  });

  it("clicking an image or a diagram opens the lightbox; Escape closes it", async () => {
    const { target, destroy } = mountInto(MarkdownView, { source: `![pic](img/p.png)\n\n${FENCE}` });
    target.querySelector<HTMLImageElement>("img.md-img")!.click();
    flushSync();
    const box = (): HTMLElement | null => document.querySelector('[data-testid="md-lightbox"]');
    expect(box()?.querySelector("img")?.getAttribute("src")).toContain("img/p.png");
    box()!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    flushSync();
    expect(box()).toBeNull();
    await vi.waitFor(() => {
      flushSync();
      if (!target.querySelector(".md-diagram img")) throw new Error("no diagram");
    });
    target.querySelector<HTMLImageElement>(".md-diagram img")!.click();
    flushSync();
    expect(box()?.querySelector("img")?.getAttribute("src")).toMatch(/^data:image\/svg\+xml/);
    destroy();
  });

  it("mentionsAssets gates the inbox fetch", () => {
    expect(mentionsAssets("plain", null, undefined)).toBe(false);
    expect(mentionsAssets("plain", "see ![x](assets/x.png)")).toBe(true);
  });
});
