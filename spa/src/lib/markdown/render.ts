// mdast -> DOM renderer — faithful TS port of
// spike/cm-remark/src/lib/render.mjs (ADR 0001 §3.1). Every text node it
// creates is registered as a leaf with its source span, so a DOM
// selection over the rendered output maps back to canonical-doc offsets
// deterministically (anchor.ts does the mapping; this file only produces
// tracked DOM).
//
// Renderer rules that keep mapping exact:
//   - one DOM Text node per mdast text leaf (never merge adjacent leaves),
//   - no untracked text anywhere (list markers/quotes are CSS, not text),
//   - hard breaks are <br> (no text), images carry no mappable text.
//
// By-construction DOM — NO innerHTML anywhere; that IS the sanitization
// acceptance (journal ruling supersedes the spec's markdown-it+DOMPurify
// sketch). Raw HTML nodes render as TEXT inside a <pre>/<span>, never as
// markup. Two SPA-side additions over the spike (both logged):
//   - links are forced target=_blank rel=noopener (spec),
//   - link URLs are scheme-guarded (http/https/mailto or relative);
//     anything else (javascript:, data:, …) renders as plain text, never
//     as a clickable anchor,
//   - image `src` runs through the SAME scheme guard (TCK-0024 fold-in of
//     the TCK-0023 LOW finding): an unsafe image URL renders nothing and
//     logs a warning — images carry no mappable text (not even the alt),
//     so there is no inert-text fallback that would keep the selection
//     mapping whole.
//   - TCK-hg07: images are `img.md-img` (lazy, async, no Referer);
//     remote (absolute http/https) images render as a click-to-load
//     `button.md-remote-img` and make no request until clicked. Mermaid
//     fences stay tracked code blocks; markdown/mermaid.ts hydrates them
//     in a post-render pass.

import { unified } from "unified";
import remarkParse from "remark-parse";
import remarkGfm from "remark-gfm";
import { canonicalizeDocument, alignLeaf, type RenderedLeaf } from "./anchor.ts";
import { extractLeaves, type LeafDesc, type MdnsNode } from "./leaves.ts";

export interface RenderResult {
  root: HTMLElement;
  doc: string;
  leaves: RenderedLeaf[];
  warnings: string[];
}

export function parseCanonical(rawMarkdown: string): { doc: string; tree: MdnsNode } {
  const doc = canonicalizeDocument(rawMarkdown);
  const tree = unified().use(remarkParse).use(remarkGfm).parse(doc) as unknown as MdnsNode;
  return { doc, tree };
}

// Is `url` safe to attach as an href? Allow http(s)/mailto and
// scheme-relative/relative URLs; refuse everything else (javascript:,
// data:, vbscript:, unknown schemes).
export function safeUrl(url: string): boolean {
  const trimmed = url.trim();
  const lowered = trimmed.toLowerCase();
  if (lowered.startsWith("javascript:") || lowered.startsWith("vbscript:")) return false;
  if (/^[a-z][a-z0-9+.-]*:/i.test(trimmed)) {
    return lowered.startsWith("http:") || lowered.startsWith("https:") || lowered.startsWith("mailto:");
  }
  return true; // relative, protocol-relative, fragment, query — no scheme
}

// Percent-decode an asset filename from a markdown URL; a malformed
// escape keeps the raw text (it then simply misses the map).
function safeDecode(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/** Mark an element that resolved through the asset map (TCK-xfx1):
 * attributes only, the embed pass (embeds.ts) reads them. */
export function markAsset(el: HTMLElement, file: string): void {
  el.classList.add("md-asset");
  el.dataset.asset = file;
}

/** The host of an absolute http(s) or protocol-relative image URL —
 * `null` for a relative (same-origin, asset-route) one. */
export function remoteHost(url: string): string | null {
  const trimmed = url.trim();
  if (!/^(?:https?:)?\/\//i.test(trimmed)) return null;
  try {
    return new URL(trimmed, "https://placeholder.invalid").host || null;
  } catch {
    return null;
  }
}

/**
 * A markdown `<img>` (TCK-hg07): column-sized by the hosts' `.md-img`
 * CSS, lazy, async-decoded, and never sending a Referer. A click opens
 * the host's lightbox (delegated — see MarkdownView/CommentableDoc).
 */
export function markdownImage(document: Document, url: string, alt: string): HTMLImageElement {
  const el = document.createElement("img");
  el.className = "md-img";
  el.alt = alt;
  // Attributes, not IDL properties: they serialize the same everywhere.
  el.setAttribute("loading", "lazy");
  el.setAttribute("decoding", "async");
  el.setAttribute("referrerpolicy", "no-referrer");
  el.src = url;
  return el;
}

// Remote image URLs the viewer clicked to load this session: a host
// re-render (a comment change, a theme switch) keeps showing them instead
// of falling back to the placeholder. In memory only — a reload asks again.
const loadedRemote = new Set<string>();

/**
 * The click-to-load placeholder for a remote image: a button labelled by
 * CSS `attr(data-host)` (no text node — images carry no tracked text),
 * named for assistive tech by its aria-label. The click swaps in the
 * real `<img>` (still no-referrer).
 */
function remotePlaceholder(document: Document, url: string, alt: string, host: string): HTMLButtonElement {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "md-remote-img";
  button.dataset.host = host;
  button.dataset.testid = "md-remote-img";
  button.title = url;
  button.setAttribute("aria-label", alt === "" ? `Load image from ${host}` : `Load image from ${host}: ${alt}`);
  button.addEventListener("click", (event) => {
    event.preventDefault();
    event.stopPropagation();
    loadedRemote.add(url);
    button.replaceWith(markdownImage(document, url, alt));
  });
  return button;
}

export interface RenderDocumentOptions {
  /**
   * TCK-0088: filename → byte-route URL for the ticket's assets. An image
   * whose src is the canonical relative form `assets/<name>` renders
   * through this map (the mirror-relative reference renders on GitHub;
   * the SPA serves the bytes from the API). A relative asset ref with NO
   * map entry renders nothing and warns — a dangling reference is a
   * missing file, and a silent 404 <img> would read as a rendering bug.
   * Links (`[spec.pdf](assets/spec.pdf)`, TCK-nmah) rewrite through the
   * same map; an unmapped one keeps its href (the label must render).
   */
  assetUrls?: Map<string, string>;
}

export function renderDocument(rawMarkdown: string, dom: Document, options?: RenderDocumentOptions): RenderResult {
  const { doc, tree } = parseCanonical(rawMarkdown);
  const { leaves: leafDescs } = extractLeaves(doc, tree);
  const warnings: string[] = [];
  const document = dom;
  const root = document.createElement("div");
  root.className = "md-render";

  let cursor = 0; // next unconsumed leaf descriptor (in document order)
  const blockStack: HTMLElement[] = [];
  const leaves: RenderedLeaf[] = [];

  const takeLeaf = (desc: LeafDesc, el: Node): void => {
    const node = document.createTextNode(desc.rendered);
    const leaf: RenderedLeaf = {
      node,
      srcStart: desc.srcStart,
      srcEnd: desc.srcEnd,
      // Only mdast text nodes get parser decoding (escapes + entity
      // references); code/inlineCode/html leaves are verbatim source.
      align: alignLeaf(doc, desc.srcStart, desc.srcEnd, desc.rendered, desc.kind === "text"),
      block: blockStack[blockStack.length - 1] ?? root,
    };
    leaves.push(leaf);
    el.appendChild(node);
  };

  // ---- inline -----------------------------------------------------------------

  const renderInline = (parent: Node, nodes?: MdnsNode[] | null): void => {
    for (const node of nodes ?? []) {
      switch (node.type) {
        case "text":
        case "inlineCode":
        case "html": {
          const desc = leafDescs[cursor];
          cursor += 1;
          if (!desc) break;
          if (node.type === "inlineCode") {
            const code = document.createElement("code");
            parent.appendChild(code);
            takeLeaf(desc, code);
          } else if (node.type === "html") {
            const span = document.createElement("span");
            span.className = "raw-inline";
            parent.appendChild(span);
            takeLeaf(desc, span);
          } else {
            takeLeaf(desc, parent);
          }
          break;
        }
        case "strong": {
          const el = document.createElement("strong");
          parent.appendChild(el);
          renderInline(el, node.children);
          break;
        }
        case "emphasis": {
          const el = document.createElement("em");
          parent.appendChild(el);
          renderInline(el, node.children);
          break;
        }
        case "delete": {
          const el = document.createElement("del");
          parent.appendChild(el);
          renderInline(el, node.children);
          break;
        }
        case "link": {
          let url = node.url ?? "#";
          let asset: string | null = null;
          // TCK-nmah (q-a513ak4): `[spec.pdf](assets/spec.pdf)` rewrites
          // through the same filename → byte-route map as images (left
          // as written otherwise, so the label still renders as a link).
          const linkRef = /^assets\/([^/?#]+)$/.exec(url);
          const linkName = linkRef?.[1];
          if (linkName !== undefined && options?.assetUrls) {
            const file = safeDecode(linkName);
            const mapped = options.assetUrls.get(file);
            if (mapped !== undefined && safeUrl(mapped)) {
              url = mapped;
              asset = file;
            }
          }
          if (safeUrl(url)) {
            const el = document.createElement("a");
            el.href = url;
            if (node.title) el.title = node.title;
            // SPA-side (spec): links open in a new tab, never this app.
            el.target = "_blank";
            el.rel = "noopener";
            if (asset !== null) markAsset(el, asset);
            parent.appendChild(el);
            renderInline(el, node.children);
          } else {
            // Unsafe scheme: render the label as inert text — never a
            // clickable anchor, never dropped (selection mapping stays
            // whole because the children still render).
            const span = document.createElement("span");
            span.className = "unsafe-link";
            parent.appendChild(span);
            renderInline(span, node.children);
          }
          break;
        }
        case "image": {
          let url = node.url ?? "";
          let asset: string | null = null;
          const assetRef = /^assets\/([^/]+)$/.exec(url);
          const assetName = assetRef?.[1];
          if (assetRef && assetName !== undefined && options?.assetUrls) {
            const file = safeDecode(assetName);
            const mapped = options.assetUrls.get(file);
            if (mapped !== undefined && safeUrl(mapped)) {
              url = mapped;
              asset = file;
            } else {
              warnings.push(`unresolved asset reference skipped: ${url}`);
              break;
            }
          }
          if (safeUrl(url)) {
            const host = remoteHost(url);
            if (host !== null && !loadedRemote.has(url)) {
              // TCK-hg07 (q-k3mxsf6): a remote image makes NO request
              // until the viewer clicks its placeholder (a pulled ticket
              // must not leak the viewer's IP/time to a third party).
              parent.appendChild(remotePlaceholder(document, url, node.alt ?? "", host));
            } else {
              const el = markdownImage(document, url, node.alt ?? "");
              if (asset !== null) markAsset(el, asset);
              parent.appendChild(el);
            }
          } else {
            // Unsafe scheme on an image src: render nothing (an <img> with
            // a javascript:/data: URL is a script-execution channel, and
            // image alt text is NOT a tracked leaf — emitting it as text
            // would break the selection mapping). Reported, never silent.
            warnings.push(`unsafe image scheme skipped: ${url}`);
          }
          break;
        }
        case "break": {
          parent.appendChild(document.createElement("br"));
          break;
        }
        default:
          renderInline(parent, node.children);
      }
    }
  };

  // ---- blocks -------------------------------------------------------------------

  const renderBlocks = (parent: Node, nodes?: MdnsNode[] | null): void => {
    for (const node of nodes ?? []) {
      switch (node.type) {
        case "paragraph": {
          const el = document.createElement("p");
          parent.appendChild(el);
          withBlock(el, () => renderInline(el, node.children));
          break;
        }
        case "heading": {
          const el = document.createElement(`h${Math.min(Math.max(node.depth ?? 1, 1), 6)}`);
          parent.appendChild(el);
          withBlock(el, () => renderInline(el, node.children));
          break;
        }
        case "blockquote": {
          const el = document.createElement("blockquote");
          parent.appendChild(el);
          renderBlocks(el, node.children);
          break;
        }
        case "list": {
          const el = document.createElement(node.ordered ? "ol" : "ul");
          if (node.ordered && typeof node.start === "number" && node.start !== 1) {
            (el as HTMLOListElement).start = node.start;
          }
          parent.appendChild(el);
          for (const item of node.children ?? []) {
            const li = document.createElement("li");
            el.appendChild(li);
            renderBlocks(li, item.children);
          }
          break;
        }
        case "code": {
          const pre = document.createElement("pre");
          const code = document.createElement("code");
          if (node.lang) code.className = `language-${node.lang}`;
          pre.appendChild(code);
          parent.appendChild(pre);
          const desc = leafDescs[cursor];
          cursor += 1;
          if (desc) withBlock(pre, () => takeLeaf(desc, code));
          break;
        }
        case "table": {
          const table = document.createElement("table");
          parent.appendChild(table);
          const rows = node.children ?? [];
          const aligns = node.align ?? [];
          const renderRow = (row: MdnsNode, cellTag: string, section: HTMLElement): void => {
            const tr = document.createElement("tr");
            section.appendChild(tr);
            (row.children ?? []).forEach((cell, i) => {
              const cellEl = document.createElement(cellTag);
              const align = aligns[i];
              if (align) cellEl.style.textAlign = align;
              tr.appendChild(cellEl);
              withBlock(cellEl, () => renderInline(cellEl, cell.children));
            });
          };
          if (rows.length > 0) {
            const thead = document.createElement("thead");
            table.appendChild(thead);
            renderRow(rows[0] as MdnsNode, "th", thead);
          }
          if (rows.length > 1) {
            const tbody = document.createElement("tbody");
            table.appendChild(tbody);
            for (const row of rows.slice(1)) renderRow(row, "td", tbody);
          }
          break;
        }
        case "thematicBreak": {
          parent.appendChild(document.createElement("hr"));
          break;
        }
        case "html": {
          const pre = document.createElement("pre");
          pre.className = "raw-html";
          parent.appendChild(pre);
          const desc = leafDescs[cursor];
          cursor += 1;
          if (desc) withBlock(pre, () => takeLeaf(desc, pre));
          break;
        }
        default:
          // Unknown block: render nothing (no untracked text allowed).
          warnings.push(`unrendered block type: ${node.type}`);
      }
    }
  };

  const withBlock = (el: HTMLElement, fn: () => void): void => {
    blockStack.push(el);
    fn();
    blockStack.pop();
  };

  renderBlocks(root, tree.children);

  if (cursor !== leafDescs.length) {
    warnings.push(`leaf consumption mismatch: rendered ${cursor} of ${leafDescs.length}`);
  }
  return { root, doc, leaves, warnings };
}
