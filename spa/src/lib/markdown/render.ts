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
//
// TCK-k59a: with `options.page` the source is a project document (a markdown
// file of the repository), not a ticket text. Only then: links and images go
// through the page's hooks, headings and raw HTML anchors get ids
// (`slugs.ts`), comments and bare anchors are hidden (`rawHtml.ts`), front
// matter is a code block, and reference links and footnotes render. Without
// it nothing changes.

import { unified } from "unified";
import remarkParse from "remark-parse";
import remarkFrontmatter from "remark-frontmatter";
import remarkGfm from "remark-gfm";
import { canonicalizeDocument, alignLeaf, alignLines, type RenderedLeaf } from "./anchor.ts";
import { extractLeaves, type LeafDesc, type MdnsNode } from "./leaves.ts";
import { readComments, readRawHtml, type RawHtml } from "./rawHtml.ts";
import { ANCHOR_PREFIX, Slugs } from "./slugs.ts";

export interface RenderResult {
  root: HTMLElement;
  doc: string;
  leaves: RenderedLeaf[];
  warnings: string[];
}

/** The project document parsed last: a render for its ticket chips or another
 * theme follows the first one, and parsing is most of a long one's time. */
let lastPage: { raw: string; parsed: { doc: string; tree: MdnsNode } } | null = null;

export function parseCanonical(rawMarkdown: string, page = false): { doc: string; tree: MdnsNode } {
  if (page && lastPage?.raw === rawMarkdown) return lastPage.parsed;
  const doc = canonicalizeDocument(rawMarkdown);
  if (page) {
    const parser = unified().use(remarkParse).use(remarkFrontmatter, ["yaml"]).use(remarkGfm);
    const parsed = { doc, tree: parser.parse(doc) as unknown as MdnsNode };
    lastPage = { raw: rawMarkdown, parsed };
    return parsed;
  }
  const tree = unified().use(remarkParse).use(remarkGfm).parse(doc) as unknown as MdnsNode;
  return { doc, tree };
}

/** The link and image targets a document names apart (`[b]: ./x.md`); the
 * first of a name counts. */
function collectDefinitions(node: MdnsNode, into: Map<string, MdnsNode>): void {
  if (node.type === "definition") {
    const name = node.identifier ?? "";
    if (!into.has(name)) into.set(name, { type: "definition", url: node.url, title: node.title });
  }
  for (const child of node.children ?? []) collectDefinitions(child, into);
}

/** A heading's text as GitHub reads it for its id: no markup, no images. */
function headingText(node: MdnsNode): string {
  if (node.type === "text" || node.type === "inlineCode") return node.value ?? "";
  return (node.children ?? []).map(headingText).join("");
}

function hasText(node: MdnsNode): boolean {
  return headingText(node).trim() !== "";
}

function footnoteName(node: MdnsNode): string {
  return (node.identifier ?? "").replaceAll(/\s+/g, "-");
}

function appendBreaks(document: Document, parent: Node, count: number): void {
  for (let i = 0; i < count; i++) parent.appendChild(document.createElement("br"));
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
  /** TCK-k59a: the source is a project document (see the header). */
  page?: PageHooks;
  /** TCK-e97g: HTML comments are not shown, as in a project document. */
  hideComments?: boolean;
}

/** Where a link of a project document leads. */
export type LinkTarget =
  /** Out of the app, in a new tab, as a ticket's link. */
  | { kind: "external"; href: string }
  /** A page of this app; `file` is one to look at, not to read. */
  | { kind: "page"; href: string; file?: boolean }
  /** A place in this document. */
  | { kind: "fragment"; fragment: string }
  /** Nowhere; `why` is its title. */
  | { kind: "broken"; why: string };

export interface PageHooks {
  resolveLink: (href: string) => LinkTarget;
  /** The URL that serves an image, or null when there is none. */
  resolveImage: (src: string) => string | null;
}

export function renderDocument(rawMarkdown: string, dom: Document, options?: RenderDocumentOptions): RenderResult {
  const page = options?.page;
  const hideComments = options?.hideComments ?? false;
  const { doc, tree } = parseCanonical(rawMarkdown, page !== undefined);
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
      align: desc.lines
        ? alignLines(doc, desc.srcStart, desc.srcEnd, desc.rendered)
        : alignLeaf(doc, desc.srcStart, desc.srcEnd, desc.rendered, desc.kind === "text"),
      block: blockStack[blockStack.length - 1] ?? root,
    };
    leaves.push(leaf);
    el.appendChild(node);
  };

  // ---- project documents (TCK-k59a) ---------------------------------------------

  const slugs = new Slugs();
  const ids = new Set<string>();
  const definitions = new Map<string, MdnsNode>();
  if (page) collectDefinitions(tree, definitions);
  let anchorOpen = false; // a hidden inline `<a>` waits for its `</a>`

  // Once per document: a second element of that name is no target.
  const takeId = (el: HTMLElement, name: string): void => {
    if (name === "" || ids.has(name)) return;
    ids.add(name);
    el.id = ANCHOR_PREFIX + name;
  };

  /** What an html node stands for; null: its source is shown. */
  const rawHtml = (value: string, anchorOpen = false): RawHtml | null => {
    if (page) return readRawHtml(value, anchorOpen);
    return hideComments ? readComments(value) : null;
  };

  // The scroll targets of a piece of raw HTML: empty elements before it.
  const renderAnchors = (parent: Node, html: RawHtml): void => {
    for (const name of html.anchors) {
      const el = document.createElement("span");
      el.className = "md-anchor";
      takeId(el, name);
      parent.appendChild(el);
    }
  };

  const renderPageLink = (parent: Node, hooks: PageHooks, node: MdnsNode): void => {
    const url = node.url ?? "";
    const target = safeUrl(url) ? hooks.resolveLink(url) : null;
    if (target === null) {
      const span = document.createElement("span");
      span.className = "unsafe-link";
      parent.appendChild(span);
      renderInline(span, node.children);
      return;
    }
    const el = document.createElement("a");
    if (node.title) el.title = node.title;
    switch (target.kind) {
      case "external":
        el.href = target.href;
        el.target = "_blank";
        el.rel = "noopener";
        // Not around an image: the sign would stand beside the picture.
        if (remoteHost(target.href) !== null && hasText(node)) el.classList.add("md-ext");
        break;
      case "page":
        el.href = target.href;
        el.classList.add("md-page");
        if (target.file) el.classList.add("md-file");
        break;
      case "fragment":
        el.setAttribute("href", `#${target.fragment}`);
        el.classList.add("md-fragment");
        break;
      case "broken":
        // Without an href: nothing to follow, its text stays.
        el.classList.add("md-broken");
        el.title = target.why;
        el.setAttribute("role", "link");
        el.setAttribute("aria-disabled", "true");
        break;
    }
    parent.appendChild(el);
    renderInline(el, node.children);
  };

  const renderPageImage = (parent: Node, hooks: PageHooks, node: MdnsNode): void => {
    const src = node.url ?? "";
    const alt = node.alt ?? "";
    if (!safeUrl(src)) {
      warnings.push(`unsafe image scheme skipped: ${src}`);
      return;
    }
    const host = remoteHost(src);
    if (host !== null && !loadedRemote.has(src)) {
      parent.appendChild(remotePlaceholder(document, src, alt, host));
      return;
    }
    const url = host === null ? hooks.resolveImage(src) : src;
    // Without a URL it is an image that fails to load: its alt text.
    const el = markdownImage(document, url ?? "", alt);
    if (url === null) el.removeAttribute("src");
    if (node.title) el.title = node.title;
    parent.appendChild(el);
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
            const html = rawHtml(node.value ?? "", anchorOpen);
            const span = document.createElement("span");
            span.className = html?.hidden ? "md-hidden" : "raw-inline";
            if (html) {
              anchorOpen = html.opensAnchor;
              renderAnchors(parent, html);
            }
            parent.appendChild(span);
            takeLeaf(desc, span);
            if (html?.hidden) appendBreaks(document, parent, html.breaks);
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
          if (page) {
            renderPageLink(parent, page, node);
            break;
          }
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
          if (page) {
            renderPageImage(parent, page, node);
            break;
          }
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
        default: {
          const definition = definitions.get(node.identifier ?? "");
          if (page && definition && node.type === "linkReference") {
            renderPageLink(parent, page, { ...definition, children: node.children });
          } else if (page && definition && node.type === "imageReference") {
            renderPageImage(parent, page, { ...definition, alt: node.alt });
          } else if (page && node.type === "footnoteReference") {
            const el = document.createElement("a");
            const name = footnoteName(node);
            el.className = "md-fragment md-footnote-ref";
            el.setAttribute("href", `#fn-${name}`);
            el.dataset.label = node.label ?? name;
            takeId(el, `fnref-${name}`);
            parent.appendChild(el);
          } else {
            renderInline(parent, node.children);
          }
        }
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
          if (page) takeId(el, slugs.next(headingText(node)));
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
          const html = rawHtml(node.value ?? "");
          if (html) renderAnchors(parent, html);
          const pre = document.createElement(html?.hidden ? "div" : "pre");
          pre.className = html?.hidden ? "md-hidden" : "raw-html";
          parent.appendChild(pre);
          const desc = leafDescs[cursor];
          cursor += 1;
          if (desc) withBlock(pre, () => takeLeaf(desc, pre));
          if (html?.hidden) appendBreaks(document, parent, html.breaks);
          break;
        }
        // Only in a project document (`page`), as the next two.
        case "yaml": {
          const pre = document.createElement("pre");
          pre.className = "md-front-matter";
          const code = document.createElement("code");
          code.className = "language-yaml";
          pre.appendChild(code);
          parent.appendChild(pre);
          const desc = leafDescs[cursor];
          cursor += 1;
          if (desc) withBlock(pre, () => takeLeaf(desc, code));
          break;
        }
        case "definition":
        case "footnoteDefinition": {
          if (!page) {
            warnings.push(`unrendered block type: ${node.type}`);
            break;
          }
          if (node.type === "definition") break; // its links have it
          const el = document.createElement("div");
          const name = footnoteName(node);
          el.className = "md-footnote";
          el.dataset.label = node.label ?? name;
          takeId(el, `fn-${name}`);
          parent.appendChild(el);
          renderBlocks(el, node.children);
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
