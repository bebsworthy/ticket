// Asset embeds (TCK-xfx1) — a POST-RENDER pass over a rendered markdown
// root, the hg07 pattern: render.ts marks what resolved to a ticket asset
// (`.md-asset`, `data-asset`) and stays synchronous; this pass dresses it.
//
// - A link alone in its paragraph embeds AFTER that paragraph: an image or
//   SVG as an image, mermaid as a diagram, everything else as a card. The
//   link itself stays where it is, tracked and anchorable.
// - A link inside a sentence keeps being a link and gets a kind chip.
// - Image syntax always embeds: an `<img>` of a kind that is not a picture
//   gives way to its embed.
// - An inline host (a question or option title) gets chips only.
// - The pass inserts no text nodes: every label is an attribute drawn by
//   CSS (markdown-media.css), so a host's leaf map and the comment anchors
//   stay valid. It runs after the comment overlays, so a link's text may be
//   split into highlight marks and followed by a marker chip.
// - Everything but mermaid is synchronous. A mermaid source is fetched once
//   per content hash; a source that does not render falls back to the card.

import type { AssetRow } from "../../api/types.ts";
import { embedsAsImage, humanSize, kindColor, KIND_META, kindOf, kindShort } from "../assetKind.ts";
import { fetchAssetText, MERMAID_FETCH_LIMIT, MERMAID_MAX_CHARS } from "../assetText.ts";
import { ICON_PATHS, KIND_ICONS } from "../../components/assets/icons.ts";
import {
  diagramDataUrl,
  isCached,
  LOAD_FAILED,
  renderDiagram,
  wait,
  type DiagramScheme,
} from "./mermaid.ts";
import { markAsset, markdownImage } from "./render.ts";

export interface EmbedOptions {
  /** file name (former names included) → row (`assetIndex`). */
  assets: Map<string, AssetRow>;
  /** file name → byte-route URL (`assetUrlMap`). */
  urls: Map<string, string>;
  scheme: DiagramScheme;
  signal?: AbortSignal;
  /** An image, a diagram or a card was clicked. */
  onOpen: (aid: string) => void;
  /** Phrasing content: chips, never cards. */
  inline?: boolean;
  /** Wait this long before a NEW mermaid fetch or render (the editor
   * preview's typing debounce). */
  delayMs?: number;
}

const SVG_NS = "http://www.w3.org/2000/svg";
const TEXT_CACHE_LIMIT = 32;
// Mermaid sources by sha256 — `null`: not a source mermaid can take.
const texts = new Map<string, string | null>();

/** Test seam: forget fetched sources. */
export function resetEmbedCache(): void {
  texts.clear();
}

/**
 * Dress every resolved asset reference under `root`. Resolves with the
 * warnings the host joins into its `md-warnings` once the diagrams are in;
 * an aborted pass stops touching the DOM.
 */
export async function hydrateAssetEmbeds(root: ParentNode, options: EmbedOptions): Promise<string[]> {
  const { assets, urls, scheme, signal, onOpen, inline = false } = options;
  const doc = (root as Node).ownerDocument ?? document;
  const diagrams: Array<{ row: AssetRow; file: string; place: (el: HTMLElement) => void }> = [];
  const lastAfter = new Map<Element, Element>();

  for (const el of Array.from(root.querySelectorAll<HTMLElement>(".md-asset"))) {
    const file = el.dataset.asset ?? "";
    const row = assets.get(file);
    const url = urls.get(file);
    if (row === undefined || url === undefined) continue;
    const picture = embedsAsImage(kindOf(row));
    const block = el.closest("p, h1, h2, h3, h4, h5, h6");
    const place = (embed: HTMLElement): void => {
      if (block === null) {
        el.replaceWith(embed);
        return;
      }
      (lastAfter.get(block) ?? block).after(embed);
      lastAfter.set(block, embed);
    };

    if (el.tagName === "IMG") {
      if (picture) openOnClick(el, row.id, onOpen);
      else if (inline) el.replaceWith(chipLink(doc, row, file, url));
      else {
        embed(row, file, url, place);
        el.remove();
        if (block !== null && block.childNodes.length === 0) block.classList.add("md-embed-host");
      }
      continue;
    }
    if (inline || !standsAlone(el)) chip(el, row);
    else embed(row, file, url, place);
  }

  if (diagrams.length === 0) return [];
  const warnings: string[] = [];
  let waited = false;
  for (const { row, file, place } of diagrams) {
    const url = urls.get(file) as string;
    const known = texts.get(row.sha256);
    if (options.delayMs && !waited && !(typeof known === "string" && isCached(known, scheme))) {
      waited = true;
      await wait(options.delayMs, signal);
    }
    if (signal?.aborted) break;
    const source = known === undefined ? await diagramSource(row, url, signal) : known;
    if (signal?.aborted) break;
    const result = source === null ? null : await renderDiagram(source, { scheme, signal });
    if (signal?.aborted) break;
    if (result !== null && "svg" in result) {
      place(figure(doc, row, file, result.svg, onOpen));
      continue;
    }
    place(card(doc, row, file, onOpen));
    if (result !== null) {
      warnings.push(result.error === LOAD_FAILED ? LOAD_FAILED : `mermaid: ${file}: ${result.error}`);
    }
  }
  return warnings;

  function embed(row: AssetRow, file: string, url: string, place: (el: HTMLElement) => void): void {
    const kind = kindOf(row);
    if (embedsAsImage(kind)) {
      const img = markdownImage(doc, url, labelOf(row));
      img.classList.add("md-embed");
      markAsset(img, file);
      openOnClick(img, row.id, onOpen);
      place(img);
    } else if (kind === "mermaid") {
      // Keeps the embeds of one paragraph in order: the diagram replaces
      // its slot when it is ready.
      const slot = doc.createElement("span");
      slot.hidden = true;
      place(slot);
      diagrams.push({ row, file, place: (el) => slot.replaceWith(el) });
    } else {
      place(card(doc, row, file, onOpen));
    }
  }
}

/** Is the link all its paragraph holds (comment overlays aside)? */
function standsAlone(link: Element): boolean {
  let el: Element = link;
  for (;;) {
    const parent = el.parentElement;
    if (parent === null) return false;
    for (const node of parent.childNodes) {
      if (node === el) continue;
      if (node.nodeType === Node.TEXT_NODE && (node as Text).data.trim() === "") continue;
      if (node instanceof Element && node.classList.contains("cmt-marker")) continue;
      return false;
    }
    if (parent.tagName === "P") return true;
    if (!parent.classList.contains("cmt-mark")) return false;
    el = parent;
  }
}

function openOnClick(el: HTMLElement, aid: string, onOpen: (aid: string) => void): void {
  // An image inside a link stays a link.
  if (el.closest("a") !== null) return;
  el.addEventListener("click", (event) => {
    // Neither the host's lightbox nor an enclosing control (an option card).
    event.stopPropagation();
    onOpen(aid);
  });
}

function captionOf(row: AssetRow): string {
  return row.caption?.trim() ?? "";
}

function labelOf(row: AssetRow): string {
  return captionOf(row) || row.filename;
}

function describe(el: HTMLElement, row: AssetRow): void {
  const kind = kindOf(row);
  el.dataset.kind = kind;
  el.style.setProperty("--kc", kindColor(kind));
}

function chip(link: HTMLElement, row: AssetRow): void {
  link.classList.add("md-asset-chip");
  link.dataset.short = kindShort(row);
  describe(link, row);
}

/** Image syntax of a kind that is not a picture, in an inline host. */
function chipLink(doc: Document, row: AssetRow, file: string, url: string): HTMLAnchorElement {
  const link = doc.createElement("a");
  link.href = url;
  link.target = "_blank";
  link.rel = "noopener";
  link.dataset.label = labelOf(row);
  link.setAttribute("aria-label", labelOf(row));
  markAsset(link, file);
  chip(link, row);
  return link;
}

function span(doc: Document, className: string, label?: string): HTMLSpanElement {
  const el = doc.createElement("span");
  el.className = className;
  if (label !== undefined) el.dataset.label = label;
  return el;
}

function card(doc: Document, row: AssetRow, file: string, onOpen: (aid: string) => void): HTMLButtonElement {
  const kind = kindOf(row);
  const size = humanSize(row.size);
  const caption = captionOf(row);
  const el = doc.createElement("button");
  el.type = "button";
  el.className = "md-asset-card";
  el.dataset.testid = "md-asset-card";
  el.dataset.asset = file;
  el.setAttribute(
    "aria-label",
    [`Open ${row.filename}`, caption, `${KIND_META[kind].label}, ${size}`].filter((part) => part !== "").join(" — "),
  );
  describe(el, row);

  const tile = span(doc, "md-asset-tile");
  const icon = doc.createElementNS(SVG_NS, "svg");
  icon.setAttribute("viewBox", "0 0 16 16");
  icon.setAttribute("aria-hidden", "true");
  const path = doc.createElementNS(SVG_NS, "path");
  path.setAttribute("d", ICON_PATHS[KIND_ICONS[kind]]);
  icon.append(path);
  tile.append(icon, span(doc, "md-asset-short", kindShort(row)));

  const text = span(doc, "md-asset-text");
  text.append(span(doc, "md-asset-name", row.filename));
  if (caption !== "") text.append(span(doc, "md-asset-caption", caption));
  text.append(span(doc, "md-asset-meta", `${KIND_META[kind].label} · ${size}`));
  el.append(tile, text);
  openOnClick(el, row.id, onOpen);
  return el;
}

function figure(
  doc: Document,
  row: AssetRow,
  file: string,
  svg: string,
  onOpen: (aid: string) => void,
): HTMLElement {
  const el = doc.createElement("figure");
  el.className = "md-diagram";
  el.dataset.testid = "md-asset-diagram";
  markAsset(el, file);
  const img = doc.createElement("img");
  img.alt = labelOf(row);
  img.decoding = "async";
  img.src = diagramDataUrl(svg);
  el.append(img);
  openOnClick(img, row.id, onOpen);
  return el;
}

/** The mermaid source, or null when the file is not one mermaid can take
 * (binary, too long). A failed fetch is not remembered. */
async function diagramSource(row: AssetRow, url: string, signal?: AbortSignal): Promise<string | null> {
  let source: string | null;
  try {
    const { text, truncated, binary } = await fetchAssetText(url, MERMAID_FETCH_LIMIT, signal);
    source = binary || truncated || text.length > MERMAID_MAX_CHARS ? null : text;
  } catch {
    return null;
  }
  texts.set(row.sha256, source);
  if (texts.size > TEXT_CACHE_LIMIT) texts.delete(texts.keys().next().value as string);
  return source;
}
