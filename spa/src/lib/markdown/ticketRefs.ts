// Ticket references (TCK-ag4w, from TCK-paa6's links) — a pass over the
// renderer's tracked text: an id of the current project (`<CODE>-<suffix>`,
// canonical or legacy) that names a ticket becomes a chip, a link and (with
// `menu`) a button.
//
//   <span class="tref"><a class="tid" href="/<code>/t/<ID>">ID</a><button class="tref-more"></button></span>
//
// - It works on the LEAVES, before the comment overlays: a leaf that holds an
//   id is split, and every piece is registered again with its own source
//   span. The text on the page, the anchors and what a copy gives stay the
//   same. The status dot and the chevron are CSS; nothing adds a text node.
// - Text in `code`, `pre`, `kbd`, raw HTML, links and refused links is left
//   alone; so are ids inside file names, paths and URLs.
// - Only ids in `rows` (the server's answer) link, and never the ticket the
//   text is on. A deleted ticket links, struck through, without a menu.
// - Built from DOM nodes, never innerHTML.
//
// `lib/ticketRefs.svelte.ts` asks the server and drives this.

import type { RefRow } from "../../api/refs.ts";
import { statusColor } from "../statusColor.ts";
import { codePoints, type RenderedLeaf } from "./anchor.ts";

const SKIP = "code, pre, kbd, a, button, .raw-inline, .raw-html, .md-hidden, .unsafe-link";
const CODE = /^[A-Za-z][A-Za-z0-9]*$/;

export interface FoundRef {
  id: string;
  /** UTF-16 offsets. */
  start: number;
  end: number;
}

/** `code`'s ids in a rendered text, each standing alone as a word. */
export function findTicketRefs(text: string, code: string): FoundRef[] {
  if (!CODE.test(code)) return [];
  const pattern = new RegExp(
    `(?<![0-9A-Za-z_.\\\\=&?@#%-])${code}-[0-9a-z]{2,}(?![-.@]?[0-9A-Za-z_])(?![/\\\\](?!${code}-)[0-9A-Za-z_.])`,
    "g",
  );
  const found: FoundRef[] = [];
  for (const match of text.matchAll(pattern)) {
    const start = match.index;
    // `docs/TCK-k3v9` is a path; `TCK-k3v9/TCK-a111` is two tickets.
    if (text[start - 1] === "/" && found.at(-1)?.end !== start - 1) continue;
    found.push({ id: match[0], start, end: start + match[0].length });
  }
  return found;
}

/** Every id a markdown source may come to show, once each: what to ask the
 * server about. Looser than `findTicketRefs` (the source has markup around
 * the ids). */
export function candidateIds(source: string, code: string): string[] {
  if (!CODE.test(code)) return [];
  return [...new Set(source.match(new RegExp(`${code}-[0-9a-z]{2,}(?![0-9A-Za-z])`, "g")) ?? [])].sort();
}

export interface RefPass {
  code: string;
  /** The tickets behind the ids; an id without one stays text. */
  row: (id: string) => RefRow | undefined;
  /** The chips carry the actions button. */
  menu: boolean;
  /** A plain click on the link. */
  onopen: (id: string) => void;
  /** The button. */
  onmenu: (row: RefRow, chip: HTMLElement) => void;
}

/** Turn the references in `leaves` into chips. Returns the leaves to anchor
 * against: the pieces of a split leaf in its place. */
export function wrapTicketRefs(leaves: RenderedLeaf[], pass: RefPass): RenderedLeaf[] {
  const out: RenderedLeaf[] = [];
  for (const leaf of leaves) {
    const refs = linkable(leaf) ? findTicketRefs(leaf.node.data, pass.code).filter((ref) => pass.row(ref.id)) : [];
    if (refs.length === 0) {
      out.push(leaf);
      continue;
    }
    const text = leaf.node.data;
    const chars = (at: number): number => codePoints(text.slice(0, at)).length;
    let node = leaf.node;
    let at = 0;
    const take = (end: number): Text => {
      const piece = node;
      if (end < text.length) node = node.splitText(end - at);
      out.push(slice(leaf, piece, chars(at), chars(end)));
      at = end;
      return piece;
    };
    for (const ref of refs) {
      if (ref.start > at) take(ref.start);
      wrap(take(ref.end), ref.id, pass);
    }
    if (at < text.length) take(text.length);
  }
  return out;
}

function linkable(leaf: RenderedLeaf): boolean {
  return leaf.node.parentElement !== null && leaf.node.parentElement.closest(SKIP) === null;
}

function slice(leaf: RenderedLeaf, node: Text, from: number, to: number): RenderedLeaf {
  const map = leaf.align.renderCharToSrc;
  return {
    node,
    srcStart: map[from] as number,
    srcEnd: map[to] as number,
    align: {
      renderCharToSrc: map.subarray(from, to + 1),
      rChars: leaf.align.rChars.slice(from, to),
      verbatim: leaf.align.verbatim,
    },
    block: leaf.block,
  };
}

function wrap(text: Text, id: string, pass: RefPass): void {
  const row = pass.row(id) as RefRow;
  const dom = text.ownerDocument;
  const chip = dom.createElement("span");
  chip.className = "tref";
  chip.dataset.ref = id;
  const link = dom.createElement("a");
  link.className = "tid";
  link.href = `/${pass.code}/t/${encodeURIComponent(row.id)}`;
  link.draggable = false; // a drag over the id selects text
  link.addEventListener("click", (event) => {
    // A comment's marker sits inside the link: its thread, not the ticket.
    if ((event.target as Element | null)?.closest(".cmt-marker")) {
      event.preventDefault();
      return;
    }
    event.stopPropagation();
    if (event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    if (!selecting(chip)) pass.onopen(row.id);
  });
  text.replaceWith(chip);
  link.append(text);
  chip.append(link);
  if (pass.menu && !row.deleted) {
    const more = dom.createElement("button");
    more.type = "button";
    more.className = "tref-more";
    more.setAttribute("aria-haspopup", "menu");
    more.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      const now = pass.row(id);
      if (now && !now.deleted) pass.onmenu(now, chip);
    });
    chip.append(more);
  }
  paintRef(chip, row);
}

/** The click ended a drag that selected some of the chip's text. */
function selecting(chip: HTMLElement): boolean {
  const selection = chip.ownerDocument.getSelection();
  return selection !== null && !selection.isCollapsed && selection.containsNode(chip, true);
}

/** Show `row`'s title and status on its chip. Attributes only: run again
 * when the ticket changes. */
export function paintRef(chip: HTMLElement, row: RefRow): void {
  const state = row.deleted ? "deleted" : row.status;
  chip.style.setProperty("--st", statusColor(row.status));
  chip.toggleAttribute("data-deleted", row.deleted);
  const link = chip.querySelector("a.tid");
  link?.setAttribute("title", `${row.id} · ${row.title} — ${state}`);
  link?.setAttribute("aria-label", `${chip.dataset.ref}: ${row.title} (${state})`);
  chip.querySelector(".tref-more")?.setAttribute("aria-label", `Link ${row.id} to this ticket`);
  chip.querySelector(".tref-more")?.setAttribute("title", `Link ${row.id} to this ticket`);
}
