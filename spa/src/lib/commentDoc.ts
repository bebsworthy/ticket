// The comment surface's pure logic (TCK-0026): overlay planning over the
// ported anchor engine (ADR 0001 §3.1 — lib/markdown), the composer's POST
// body, the show-removed toggle, and the open-count. CommentableDoc.svelte
// renders these plans; the server stays the authority (extraction wins) —
// nothing here validates anchors, it maps stored rows onto the rendered
// document. All DOM work is by-construction (createElement/splitText only,
// no innerHTML anywhere — the markdown.test.ts source-scan ban).
//
// Overlay states (SPEC §4.2):
//   anchored (open)   -> highlight mark(s) + a marker chip on the first
//   anchored (closed) -> same marks, dimmed, strike on the marker chip
//   drifted           -> marker chip WITHOUT a span highlight + a
//                        "(drifted)" chip in the popover — never hidden
//   removed (soft)    -> visible ONLY under the show-removed toggle

import {
  applyDriftNotice,
  parseAnchor,
  RenderContext,
  type Anchor,
  type RenderedLeaf,
} from "./markdown/anchor.ts";
import type { CommentRow, CommentView, ContentTarget } from "../api/types.ts";
import { DOCUMENTS } from "./documents.ts";

/** A selection's anchor triple — `selectionToAnchor`'s shape. */
export interface AnchorSpan {
  from: string;
  to: string;
  src_text: string;
}

/** The composer's POST body — exactly the CLI `comment add` flag set. */
export function buildCommentBody(
  target: ContentTarget,
  span: AnchorSpan,
  text: string,
): { target: string; from: string; to: string; src_text: string; text: string } {
  return { target, from: span.from, to: span.to, src_text: span.src_text, text };
}

/**
 * Rows the overlays render: the server's visible rows plus, under the
 * toggle, this session's removal tombstones. The API hides removed
 * comments everywhere (the CLI's `comment list --all` has no route twin —
 * a logged deviation), so a tombstone exists only in the tab that removed
 * it; other tabs just see the comment disappear.
 */
export function visibleComments<Row extends CommentRow>(
  rows: Row[],
  tombstones: Row[],
  showRemoved: boolean,
  showResolved = true,
): Row[] {
  // TCK-0099: the comments filter's resolved level — a closed (resolved)
  // row hides unless the filter reveals it; removed rows ride their own
  // toggle (the filter's top level implies both).
  const keep = (row: CommentRow): boolean => showResolved || row.status !== "closed";
  if (!showRemoved) return rows.filter(keep);
  const live = new Set(rows.map((row) => row.id));
  return [...rows, ...tombstones.filter((row) => !live.has(row.id))].filter(keep);
}

/**
 * TCK-0099: the detail toolbar's comments filter — one control, three
 * cumulative levels (open → + resolved → + removed). `?all=1` deep-links
 * the top level (the old show-removed toggle's link).
 */
export type CommentFilter = "open" | "resolved" | "all";

export const COMMENT_FILTERS: ReadonlyArray<{ value: CommentFilter; label: string }> = [
  { value: "open", label: "Open comments" },
  { value: "resolved", label: "Open + resolved" },
  { value: "all", label: "All, incl. removed" },
];

/** The filter's two visibility switches. */
export function filterFlags(filter: CommentFilter): { showResolved: boolean; showRemoved: boolean } {
  return { showResolved: filter !== "open", showRemoved: filter === "all" };
}

/**
 * TCK-0099: the marker's tooltip — the comment's first non-blank line
 * (trimmed, capped at 80 chars), never the anchor coordinates; a
 * resolved / drifted / removed state rides as a suffix.
 */
export function commentTooltip(comment: CommentRow): string {
  const first = comment.text.split("\n").map((line) => line.trim()).find((line) => line.length > 0) ?? "";
  const chars = [...first];
  let tip = chars.length > 80 ? `${chars.slice(0, 79).join("")}…` : first;
  if (tip.length === 0) tip = "Comment";
  const states: string[] = [];
  if (comment.status === "closed") states.push("resolved");
  if (comment.drifted) states.push("drifted");
  if (comment.deleted_at) states.push("removed");
  return states.length > 0 ? `${tip} (${states.join(", ")})` : tip;
}

/**
 * TCK-0099: the Comments tab's rows — every thread on every document
 * (description, spec, report), each document in anchor order (open and resolved
 * interleaved by position, like the page reads). Unparseable anchors
 * sink to their document's end.
 */
export function commentThreads(rows: CommentView[]): CommentView[] {
  const key = (raw: string): Anchor => {
    try {
      return parseAnchor(raw);
    } catch {
      return { line: Number.MAX_SAFE_INTEGER, char: Number.MAX_SAFE_INTEGER };
    }
  };
  const rank = (target: ContentTarget): number => DOCUMENTS.indexOf(target);
  return [...rows].sort((a, b) => {
    const aa = key(a.from);
    const bb = key(b.from);
    return rank(a.target) - rank(b.target) || aa.line - bb.line || aa.char - bb.char;
  });
}

/**
 * The open-comment count — the store's `ticket_counts` rule
 * (`status = 'open' AND deleted_at IS NULL`) over the visible rows.
 */
export function openCommentCount(rows: CommentRow[]): number {
  return rows.filter((row) => row.status === "open" && !row.deleted_at).length;
}

/**
 * The OPEN threads in document order (anchor line, then char) — the
 * reading-view presence chip's count and its jump target share this one
 * derivation (TCK-0061). Drifted open rows COUNT (they need attention and
 * render a marker) and sort by their stored (stale) `from`; removed rows
 * are excluded; closed rows are excluded — the band/mark stay visible for
 * closed threads, but the chip counts only what still wants a read. An
 * unparseable stored anchor sorts last rather than throwing (the plan
 * degrades it to drifted elsewhere; here it just sinks).
 */
export function threadOrder<Row extends CommentRow>(rows: Row[]): Row[] {
  const key = (raw: string): Anchor => {
    try {
      return parseAnchor(raw);
    } catch {
      return { line: Number.MAX_SAFE_INTEGER, char: Number.MAX_SAFE_INTEGER };
    }
  };
  return rows
    .filter((row) => row.status === "open" && !row.deleted_at)
    .sort((a, b) => {
      const aa = key(a.from);
      const bb = key(b.from);
      return aa.line - bb.line || aa.char - bb.char;
    });
}

/** The first open thread's id in document order — `undefined` when none. */
export function firstThread(rows: CommentRow[]): string | undefined {
  return threadOrder(rows)[0]?.id;
}

/** Whether `span`, selected in the text `then`, is the same place in the
 * text `now`: nothing up to the end of its last line changed (TCK-qg4r).
 * Anything else could be another place that reads the same. */
export function sameSpan(then: string, now: string, span: AnchorSpan): boolean {
  if (then === now) return true;
  const { line } = parseAnchor(span.to);
  const upTo = (doc: string): string => doc.split("\n", line).join("\n");
  return upTo(then) === upTo(now);
}

// --- overlay planning -----------------------------------------------------------------

export type OverlayKind = "anchored" | "drifted";

/** One comment's overlay plan: anchored → highlight pieces over the
 * rendered leaves; drifted → a marker WITHOUT a span. */
export interface OverlayItem {
  comment: CommentRow;
  kind: OverlayKind;
  pieces: Array<{ leaf: RenderedLeaf; rStart: number; rEnd: number }>;
}

/**
 * Plan every row's overlay against a FRESH RenderContext (the renderer's
 * leaves are pristine — application then splits text nodes). A corrupt
 * stored anchor degrades to the drifted rendering: visible, never hidden.
 */
export function planOverlays(ctx: RenderContext, rows: CommentRow[]): OverlayItem[] {
  const items: OverlayItem[] = [];
  for (const comment of rows) {
    if (comment.drifted) {
      items.push({ comment, kind: "drifted", pieces: [] });
      continue;
    }
    try {
      items.push({ comment, kind: "anchored", pieces: ctx.anchorToPieces(comment.from, comment.to).pieces });
    } catch {
      items.push({ comment, kind: "drifted", pieces: [] });
    }
  }
  return items;
}

/** One leaf's highlight segment: `[rStart, rEnd)` in rendered chars and
 * the comments covering it (stable item order — the first is outermost). */
export interface LeafSegment {
  leaf: RenderedLeaf;
  rStart: number;
  rEnd: number;
  items: OverlayItem[];
}

/**
 * Segment every marked leaf at ALL piece boundaries, so a single pass of
 * splitText wraps every comment exactly: overlapping comments nest their
 * marks per segment instead of corrupting the pristine context the pieces
 * were computed against (splitText truncates the leaf's own node — a
 * second anchorToPieces over the same context would mis-slice).
 */
export function planSegments(items: OverlayItem[]): LeafSegment[] {
  const cutsFor = new Map<RenderedLeaf, number[]>();
  const piecesFor = new Map<RenderedLeaf, Array<{ item: OverlayItem; rStart: number; rEnd: number }>>();
  for (const item of items) {
    for (const piece of item.pieces) {
      if (piece.rEnd <= piece.rStart) continue;
      if (!cutsFor.has(piece.leaf)) {
        cutsFor.set(piece.leaf, []);
        piecesFor.set(piece.leaf, []);
      }
      (cutsFor.get(piece.leaf) as number[]).push(piece.rStart, piece.rEnd);
      (piecesFor.get(piece.leaf) as Array<{ item: OverlayItem; rStart: number; rEnd: number }>).push({
        item,
        rStart: piece.rStart,
        rEnd: piece.rEnd,
      });
    }
  }
  // Leaves in document order (srcStart is monotone across the renderer's
  // leaves — pinned by the spike's ordering test); cuts ascending within.
  const leaves = [...cutsFor.keys()].sort((a, b) => a.srcStart - b.srcStart);
  const segments: LeafSegment[] = [];
  for (const leaf of leaves) {
    const cuts = [...new Set(cutsFor.get(leaf) as number[])].sort((a, b) => a - b);
    const pieces = piecesFor.get(leaf) as Array<{ item: OverlayItem; rStart: number; rEnd: number }>;
    for (let i = 0; i + 1 < cuts.length; i++) {
      const rStart = cuts[i] as number;
      const rEnd = cuts[i + 1] as number;
      const covering = pieces.filter((p) => p.rStart <= rStart && p.rEnd >= rEnd).map((p) => p.item);
      if (covering.length > 0) segments.push({ leaf, rStart, rEnd, items: covering });
    }
  }
  return segments;
}

// --- overlay application (pure DOM, jsdom-friendly) -------------------------------------

/** UTF-16 offset of the first `count` chars (code points) of `text`. */
export function u16ForChars(text: string, charCount: number): number {
  let u = 0;
  let c = 0;
  while (u < text.length && c < charCount) {
    u += (text.codePointAt(u) as number) > 0xffff ? 2 : 1;
    c += 1;
  }
  return u;
}

function markClasses(comment: CommentRow): string {
  let cls = "cmt-mark";
  if (comment.status === "closed") cls += " closed";
  if (comment.deleted_at) cls += " removed";
  return cls;
}

function makeMark(dom: Document, comment: CommentRow): HTMLElement {
  const mark = dom.createElement("mark");
  mark.className = markClasses(comment);
  mark.dataset.commentId = comment.id;
  mark.dataset.status = comment.status;
  mark.setAttribute("data-testid", "comment-mark");
  return mark;
}

function makeMarker(dom: Document, comment: CommentRow): HTMLElement {
  const marker = dom.createElement("sup");
  let cls = "cmt-marker";
  if (comment.drifted) cls += " drifted";
  if (comment.status === "closed") cls += " closed";
  if (comment.deleted_at) cls += " removed";
  marker.className = cls;
  marker.dataset.commentId = comment.id;
  marker.dataset.status = comment.status;
  if (comment.drifted) marker.dataset.drifted = "true";
  marker.setAttribute("data-testid", "comment-marker");
  // TCK-0099: the tooltip reads the comment, not its coordinates.
  marker.title = commentTooltip(comment);
  marker.textContent = "💬";
  return marker;
}

/**
 * Apply every row's overlay onto the RENDERED document — highlight marks
 * (nested per segment when comments overlap), a marker chip on each
 * comment's first segment in document order, and for drifted rows ONLY
 * the marker beside the block at the stale `from` position (the spike's
 * applyDriftNotice, verbatim).
 *
 * Also stamps the reading-view presence band (TCK-0061): every block
 * hosting an anchored comment's span gets `cmt-band` (one per block even
 * under overlap — the class list dedupes). Drifted rows never band (ADR
 * 0001 §4: drift renders the notice/marker only) and removed rows never
 * band (they render struck under the show-removed toggle); the locked
 * pane never reaches here (overlays suspended outright).
 *
 * Returns a FRESH RenderContext describing the post-overlay DOM: wrapping
 * requires splitText, which orphans the pristine context's node→leaf map
 * (the split parts are new text nodes the map has never seen), so every
 * resulting piece is re-registered with its exact sub-span and a sliced
 * align map. Selection mapping MUST use the returned context — this is
 * the composition the spike never exercised (its demo applied one
 * highlight at a time onto a fresh render).
 *
 * TCK-qg4r: with `root` (the rendered document's) no comment is without a
 * marker: one whose span shows no text (it is in an HTML comment now) has
 * it beside the block there, and where there is no block, at the end.
 */
export function applyOverlays(
  ctx: RenderContext,
  dom: Document,
  rows: CommentRow[],
  root?: HTMLElement,
): RenderContext {
  const items = planOverlays(ctx, rows);
  if (root) {
    for (const item of items) {
      if (!item.pieces.some((piece) => piece.rEnd > piece.rStart)) item.kind = "drifted";
    }
  }
  // The presence band first — it reads the PRISTINE leaves' blocks, and
  // classList on block elements is untouched by the splitText/wrap pass.
  const banded = new Set<Element>();
  for (const item of items) {
    if (item.kind !== "anchored") continue; // drifted: notice/marker only, no band
    if (item.comment.deleted_at) continue; // removed: struck rendering, no band
    for (const piece of item.pieces) {
      const block = piece.leaf.block;
      if (!banded.has(block)) {
        banded.add(block);
        block.classList.add("cmt-band");
      }
    }
  }
  for (const item of items) {
    if (item.kind !== "drifted") continue;
    const placed = applyDriftNotice(
      ctx,
      () => makeMarker(dom, item.comment),
      item.comment.from,
      item.comment.to,
      item.comment.id,
    );
    if (placed === null) root?.append(makeMarker(dom, item.comment));
  }
  const segments = planSegments(items);
  const firstSegment = new Map<string, LeafSegment>();
  for (const segment of segments) {
    for (const item of segment.items) {
      if (!firstSegment.has(item.comment.id)) firstSegment.set(item.comment.id, segment);
    }
  }
  const byLeaf = new Map<RenderedLeaf, LeafSegment[]>();
  for (const segment of segments) {
    const list = byLeaf.get(segment.leaf) ?? [];
    list.push(segment);
    byLeaf.set(segment.leaf, list);
  }
  const newLeaves: RenderedLeaf[] = [];
  for (const leaf of ctx.leaves) {
    if (!byLeaf.has(leaf)) {
      newLeaves.push(leaf); // untouched: registered as rendered
      continue;
    }
    const parent = leaf.node.parentNode;
    if (!parent) continue;
    const total = leaf.align.rChars.length;
    const text = leaf.node.data;
    // 1. Split ONCE at every interior cutpoint (descending, so offsets
    //    stay valid); each split returns the piece starting at that cut.
    const cutsAsc = [...new Set(segments.flatMap((s) => (s.leaf === leaf ? [s.rStart, s.rEnd] : [])))]
      .filter((cut) => cut > 0 && cut < total)
      .sort((a, b) => a - b);
    const pieceAt = new Map<number, Text>();
    for (let i = cutsAsc.length - 1; i >= 0; i--) {
      const cut = cutsAsc[i] as number;
      pieceAt.set(cut, leaf.node.splitText(u16ForChars(text, cut)));
    }
    const bounds = [0, ...cutsAsc, total];
    const pieces: Array<{ node: Text; cs: number; ce: number }> = [];
    for (let i = 0; i + 1 < bounds.length; i++) {
      const cs = bounds[i] as number;
      const ce = bounds[i + 1] as number;
      pieces.push({ node: cs === 0 ? leaf.node : (pieceAt.get(cs) as Text), cs, ce });
    }
    // 2. Wrap outer segments first (containing before contained): each
    //    segment's pieces move into its nested mark chain, order kept.
    const ordered = [...(byLeaf.get(leaf) as LeafSegment[])].sort(
      (a, b) => a.rStart - b.rStart || b.rEnd - a.rEnd,
    );
    for (const segment of ordered) {
      const inside = pieces.filter((p) => p.cs >= segment.rStart && p.ce <= segment.rEnd);
      if (inside.length === 0) continue;
      const marks = segment.items.map((item) => makeMark(dom, item.comment));
      const head = inside[0] as { node: Text };
      (head.node.parentNode as Node).insertBefore(marks[0] as Element, head.node);
      for (let i = 1; i < marks.length; i++) {
        (marks[i - 1] as Element).appendChild(marks[i] as Element);
      }
      for (const piece of inside) (marks[marks.length - 1] as Element).appendChild(piece.node);
      const outermost = marks[0] as Element;
      for (const item of segment.items) {
        if (firstSegment.get(item.comment.id) === segment) {
          outermost.appendChild(makeMarker(dom, item.comment));
        }
      }
    }
    // 3. Re-register every piece with its exact sub-span + sliced align.
    for (const piece of pieces) {
      const map = leaf.align.renderCharToSrc;
      newLeaves.push({
        node: piece.node,
        srcStart: map[piece.cs] as number,
        srcEnd: map[piece.ce] as number,
        align: {
          renderCharToSrc: map.subarray(piece.cs, piece.ce + 1),
          rChars: leaf.align.rChars.slice(piece.cs, piece.ce),
          verbatim: leaf.align.verbatim,
        },
        block: leaf.block,
      });
    }
  }
  return new RenderContext(ctx.doc, newLeaves);
}
