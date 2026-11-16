// Mermaid diagrams (TCK-hg07) — a POST-RENDER pass over a rendered
// markdown root. render.ts stays synchronous and keeps emitting
// ```mermaid fences as tracked `<pre><code class="language-mermaid">`
// leaves (selection mapping and comment anchors inside the source are
// untouched); this pass puts a `<figure class="md-diagram">` BEFORE each
// such `<pre>` and collapses the source behind a text-free toggle.
//
// - mermaid is a lazy chunk: the memoized `import("mermaid")` runs only
//   when a fence exists, so a page without one never requests it.
// - The SVG never becomes markup in our DOM: it is shown through an
//   `<img src="data:image/svg+xml,…">` (no script, no network), and
//   mermaid itself sanitizes labels (`securityLevel: "strict"`, its
//   bundled DOMPurify). No innerHTML anywhere (the source-scan ban).
// - Renders are serialized (mermaid is not re-entrant) and skip once
//   `signal` aborts; an LRU (64) keyed `scheme \0 source` holds the SVG
//   or the error, so the many re-runs of a host's render effect (every
//   comment change, every theme switch) cost nothing after the first.
// - The pass inserts no text nodes: a host's leaf map stays valid.

import type { MermaidConfig } from "mermaid";

type Mermaid = (typeof import("mermaid"))["default"];

export type DiagramScheme = "light" | "dark";

export interface HydrateOptions {
  scheme: DiagramScheme;
  signal?: AbortSignal;
  /** Wait this long before a NEW render (cache hits are immediate) — the
   * editor preview's typing debounce. Aborting cancels the wait. */
  delayMs?: number;
}

/** The warning a failed lazy import surfaces (the source stays visible). */
export const LOAD_FAILED = "diagram renderer failed to load — reload the page";

const CACHE_LIMIT = 64;
type Rendered = { svg: string } | { error: string };
const cache = new Map<string, Rendered>();

function cacheGet(key: string): Rendered | undefined {
  const hit = cache.get(key);
  if (hit !== undefined) {
    // Refresh recency: Map iteration order is insertion order.
    cache.delete(key);
    cache.set(key, hit);
  }
  return hit;
}

function cachePut(key: string, value: Rendered): void {
  cache.delete(key);
  cache.set(key, value);
  while (cache.size > CACHE_LIMIT) {
    const oldest = cache.keys().next().value;
    if (oldest === undefined) break;
    cache.delete(oldest);
  }
}

/** Test seam: forget cached renders and the memoized module. */
export function resetDiagramCache(): void {
  cache.clear();
  loader = null;
}

let loader: Promise<Mermaid> | null = null;

function loadMermaid(): Promise<Mermaid> {
  loader ??= import("mermaid").then(
    (module) => module.default,
    (cause: unknown) => {
      // A failed load (a stale cached `/` naming deleted chunks — the
      // docs/build.md caching seam) may succeed on a later pass.
      loader = null;
      throw cause;
    },
  );
  return loader;
}

function fontStack(): string {
  try {
    const value = getComputedStyle(document.documentElement).getPropertyValue("--tk-font").trim();
    return value === "" ? "sans-serif" : value;
  } catch {
    return "sans-serif";
  }
}

function config(scheme: DiagramScheme): MermaidConfig {
  return {
    startOnLoad: false,
    securityLevel: "strict",
    theme: scheme === "dark" ? "dark" : "default",
    // Labels stay SVG <text>: foreignObject HTML inside an <img> measures
    // and renders unreliably.
    htmlLabels: false,
    flowchart: { htmlLabels: false },
    suppressErrorRendering: true,
    fontFamily: fontStack(),
  };
}

// One render at a time, in arrival order.
let queue: Promise<unknown> = Promise.resolve();
let renderSeq = 0;

function enqueue<T>(job: () => Promise<T>): Promise<T> {
  const run = queue.then(job, job);
  queue = run.catch(() => undefined);
  return run;
}

function messageOf(cause: unknown): string {
  const text = cause instanceof Error ? cause.message : String(cause);
  const line = text.split("\n").map((part) => part.trim()).find((part) => part !== "");
  return line ?? "render failed";
}

/**
 * Give the SVG an intrinsic size: mermaid emits `width="100%"` plus an
 * inline `max-width`, which an `<img>` cannot resolve (it falls back to
 * 300×150). The viewBox carries the real geometry.
 */
export function sizedSvg(svg: string): string {
  const open = /^\s*(?:<\?xml[^>]*>\s*)?<svg\b[^>]*>/.exec(svg);
  if (!open) return svg;
  const tag = open[0];
  const box = /\bviewBox="\s*[-\d.]+[\s,]+[-\d.]+[\s,]+([\d.]+)[\s,]+([\d.]+)\s*"/.exec(tag);
  if (!box) return svg;
  const width = Math.ceil(Number(box[1]));
  const height = Math.ceil(Number(box[2]));
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) return svg;
  const next = tag
    .replace(/\s(?:width|height)="[^"]*"/g, "")
    .replace(/\sstyle="[^"]*"/, "")
    .replace(/^(\s*(?:<\?xml[^>]*>\s*)?<svg\b)/, `$1 width="${width}" height="${height}"`);
  return next + svg.slice(tag.length);
}

function wait(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (ms <= 0 || signal?.aborted) {
      resolve();
      return;
    }
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener(
      "abort",
      () => {
        clearTimeout(timer);
        resolve();
      },
      { once: true },
    );
  });
}

async function renderOne(mermaid: Mermaid, source: string, scheme: DiagramScheme): Promise<Rendered> {
  try {
    mermaid.initialize(config(scheme));
    renderSeq += 1;
    const { svg } = await mermaid.render(`tk-mermaid-${renderSeq}`, source);
    return { svg: sizedSvg(svg) };
  } catch (cause) {
    return { error: messageOf(cause) };
  }
}

function placeDiagram(pre: HTMLElement, svg: string): void {
  const doc = pre.ownerDocument;
  const figure = doc.createElement("figure");
  figure.className = "md-diagram";
  figure.dataset.testid = "md-diagram";
  const img = doc.createElement("img");
  img.alt = "diagram";
  img.decoding = "async";
  img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  // Text-free toggle: its visible label is CSS-drawn (no untracked text
  // in a tracked tree), the accessible name is the aria-label.
  const toggle = doc.createElement("button");
  toggle.type = "button";
  toggle.className = "md-diagram-toggle";
  toggle.setAttribute("aria-label", "Show diagram source");
  toggle.setAttribute("aria-expanded", "false");
  toggle.dataset.testid = "md-diagram-toggle";
  toggle.addEventListener("click", () => {
    const open = pre.classList.toggle("md-diagram-source-open");
    toggle.setAttribute("aria-expanded", open ? "true" : "false");
    toggle.setAttribute("aria-label", open ? "Hide diagram source" : "Show diagram source");
  });
  figure.append(img, toggle);
  pre.classList.add("md-diagram-source");
  // A source carrying comment highlights (CommentableDoc's overlays run
  // first) starts open: a thread must never hide behind the collapse.
  if (pre.querySelector("[data-comment-id]") !== null) {
    pre.classList.add("md-diagram-source-open");
    toggle.setAttribute("aria-expanded", "true");
    toggle.setAttribute("aria-label", "Hide diagram source");
  }
  pre.before(figure);
}

/**
 * The fence's source text. CommentableDoc's overlays run first: their
 * highlight `<mark>`s only wrap tracked text, but a comment's marker chip
 * (`sup.cmt-marker`, lib/commentDoc.ts) carries its own glyph — skip it.
 */
function fenceSource(code: HTMLElement): string {
  const walker = code.ownerDocument.createTreeWalker(code, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
    acceptNode: (node) =>
      node.nodeType === Node.ELEMENT_NODE && (node as Element).classList.contains("cmt-marker")
        ? NodeFilter.FILTER_REJECT // the whole chip subtree
        : NodeFilter.FILTER_ACCEPT,
  });
  let text = "";
  for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
    if (node.nodeType === Node.TEXT_NODE) text += (node as Text).data;
  }
  return text;
}

/**
 * Hydrate every mermaid fence under `root`. Resolves with the warnings
 * the host joins into its `md-warnings` (render errors, a failed lazy
 * import); an aborted pass resolves with what it had and stops touching
 * the DOM.
 */
export async function hydrateDiagrams(root: ParentNode, options: HydrateOptions): Promise<string[]> {
  const { scheme, signal } = options;
  const fences = Array.from(root.querySelectorAll<HTMLElement>("pre > code.language-mermaid"))
    .map((code) => ({ code, pre: code.parentElement as HTMLElement }))
    .filter(({ pre }) => !pre.classList.contains("md-diagram-source"));
  if (fences.length === 0) return [];

  let mermaid: Mermaid;
  try {
    mermaid = await loadMermaid();
  } catch {
    return signal?.aborted ? [] : [LOAD_FAILED];
  }

  const warnings: string[] = [];
  let waited = false;
  for (const { code, pre } of fences) {
    if (signal?.aborted) break;
    const source = fenceSource(code);
    const key = `${scheme}\0${source}`;
    let result = cacheGet(key);
    if (result === undefined) {
      if (options.delayMs && !waited) {
        waited = true;
        await wait(options.delayMs, signal);
      }
      if (signal?.aborted) break;
      result = await enqueue(async () => {
        const cached = cacheGet(key);
        if (cached !== undefined || signal?.aborted) return cached;
        const fresh = await renderOne(mermaid, source, scheme);
        cachePut(key, fresh);
        return fresh;
      });
      if (result === undefined) break; // aborted while queued
    }
    if (signal?.aborted) break;
    if ("svg" in result) placeDiagram(pre, result.svg);
    else warnings.push(`mermaid: ${result.error}`);
  }
  return warnings;
}
