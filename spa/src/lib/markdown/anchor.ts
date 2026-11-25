// Anchor core — faithful TS port of spike/cm-remark/src/lib/anchor.mjs
// (ADR 0001 §3.1; the `.mjs`→TS port policy: same rules, types added).
// Every rule mirrors a specific Rust definition:
//
//   canonicalizeDocument  <->  crates/ticket/src/hashes.rs canonicalize_document
//   DocMap/anchorAt        <->  crates/ticket/src/comments.rs DocMap::anchor_at
//   extractAnchorText     <->  crates/ticket/src/comments.rs extract_anchor_text
//
// The byte-for-byte cross-check harness in the spike proves the twin
// agrees with the Rust implementation (TCK-0026 ports it against the
// built binary).
//
// Units, carefully:
//   - Browser/DOM and remark offsets are UTF-16 code-unit indices.
//   - CLI anchors (`L3-C1`) count CHARS = Unicode scalar values (Rust
//     chars) — a surrogate pair is ONE char.
//   - This module converts UTF-16 -> char at the last step and never
//     mixes units before that.

// --- canonicalization (mirrors hashes::canonicalize_document) -----------------

export function canonicalizeDocument(content: string): string {
  // 1. CRLF and lone CR -> LF (order: \r\n first, then lone \r — as in Rust).
  const unified = content.replace(/\r\n/g, "\n").replace(/\r/g, "\n");
  // 2. Strip a leading UTF-8 BOM (a BOM mid-document stays).
  const debommed = unified.startsWith("﻿") ? unified.slice(1) : unified;
  // 3. Exactly one trailing LF; the empty document stays empty.
  const body = debommed.replace(/\n+$/, "");
  return body === "" ? "" : body + "\n";
}

// --- UTF-16 <-> char conversion -------------------------------------------------

export interface UnitMaps {
  u16ToChar: Int32Array;
  charToU16: number[];
  charCount: number;
}

// Maps between UTF-16 code-unit indices and char (code-point) indices over
// `doc`. A u16 index mid-surrogate-pair resolves to the pair's char index
// (lookup never fails); a char index maps to the u16 index of its first unit.
export function buildUnitMaps(doc: string): UnitMaps {
  const u16ToChar = new Int32Array(doc.length + 1);
  const charToU16: number[] = [];
  let u = 0;
  let c = 0;
  while (u < doc.length) {
    const cp = doc.codePointAt(u) as number;
    const units = cp > 0xffff ? 2 : 1;
    for (let k = 0; k < units; k++) u16ToChar[u + k] = c;
    charToU16[c] = u;
    u += units;
    c += 1;
  }
  u16ToChar[doc.length] = c;
  charToU16[c] = doc.length;
  return { u16ToChar, charToU16, charCount: c };
}

export function codePoints(text: string): string[] {
  return [...text];
}

// --- line/char geometry (mirrors comments.rs DocMap) -----------------------------

export interface Anchor {
  line: number;
  char: number;
}

interface LineSpan {
  charStart: number;
  charLen: number;
}

// One line of a document: the CHAR offset of its first char and its length
// in chars. The terminating \n belongs to no line.
export class DocMap {
  readonly doc: string;
  readonly spans: LineSpan[] = [];
  readonly totalChars: number;

  constructor(doc: string) {
    this.doc = doc;
    let charStart = 0;
    let charLen = 0;
    for (const ch of doc) {
      if (ch === "\n") {
        this.spans.push({ charStart, charLen });
        charStart += charLen + 1;
        charLen = 0;
      } else {
        charLen += 1;
      }
    }
    if (charLen > 0) this.spans.push({ charStart, charLen });
    this.totalChars = codePoints(doc).length;
  }

  // Index of the line containing charOffset (last span with charStart <= offset).
  lineAt(charOffset: number): number {
    let lo = 0;
    let hi = this.spans.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if ((this.spans[mid] as LineSpan).charStart <= charOffset) lo = mid + 1;
      else hi = mid;
    }
    return Math.max(0, lo - 1);
  }

  // The anchor for a char offset — mirrors DocMap::anchor_at: the offset on
  // a line boundary (== next line's charStart, i.e. after the newline) is
  // the FOLLOWING line's C1; before the newline it is the PREVIOUS line's
  // end cursor. Past EOF clamps to the last line's end cursor.
  anchorAt(charOffset: number): Anchor {
    const line = this.lineAt(charOffset);
    const span = this.spans[line];
    if (!span) return { line: 1, char: 1 }; // empty document
    return {
      line: line + 1,
      char: Math.min(Math.max(charOffset - span.charStart, 0), span.charLen) + 1,
    };
  }

  // The char offset of an anchor — mirrors DocMap::char_offset_of (clamping walk).
  charOffsetOf(anchor: Anchor): number {
    const span = this.spans[anchor.line - 1];
    if (!span) return this.totalChars;
    return span.charStart + Math.min(anchor.char - 1, span.charLen);
  }
}

export function formatAnchor(a: Anchor): string {
  return `L${a.line}-C${a.char}`;
}

export function parseAnchor(raw: string): Anchor {
  const m = /^L(\d+)-C(\d+)$/.exec(raw);
  if (!m) throw new Error(`invalid anchor ${JSON.stringify(raw)}`);
  return { line: Number(m[1]), char: Number(m[2]) };
}

// The lines of a canonical document as (startCharOffset, lineText) pairs.
function anchoredLines(doc: string): Array<[number, string]> {
  const body = doc.endsWith("\n") ? doc.slice(0, -1) : doc;
  let offset = 0;
  const out: Array<[number, string]> = [];
  for (const line of body.split("\n")) {
    out.push([offset, line]);
    offset += codePoints(line).length + 1;
  }
  return out;
}

// Mirrors extract_anchor_text: chars [from, to) — mid-range newlines are
// part of the span; an empty span extracts "".
export function extractAnchorText(doc: string, from: Anchor, to: Anchor): string {
  const lines = anchoredLines(doc);
  const total = codePoints(doc).length;
  const offset = (a: Anchor): number => {
    const entry = lines[a.line - 1];
    if (entry === undefined) return total;
    const [start, text] = entry;
    return start + Math.min(a.char - 1, codePoints(text).length);
  };
  const start = offset(from);
  const end = Math.max(offset(to), start);
  return codePoints(doc).slice(start, end).join("");
}

// --- rendered-text <-> source alignment -------------------------------------------
//
// A rendered text leaf can differ from its source slice where markdown
// decodes escape sequences (\* -> *) and character/entity references
// (&amp; -> &). This greedy parallel walk produces, for the leaf, the
// mapping rendered-char-index -> source-u16-offset, so selection
// boundaries inside a leaf resolve to deterministic source offsets.
//
// Anything unexplainable advances both cursors (best-effort, still
// deterministic); `verbatim` reports whether the leaf needed any of that.
//
// `decoded` says whether the parser DECODED the leaf's source (mdast text
// nodes: escapes + entity references) or rendered it raw (inlineCode/
// code/html leaves carry verbatim source). It decides the entity
// disambiguation when an entity decodes to its own first char — see
// alignLeaf.

const NAMED_ENTITIES: Record<string, string> = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  copy: "©",
  nbsp: " ",
  hellip: "…",
  mdash: "—",
  ndash: "–",
  check: "✓",
};

function decodeEntityAt(doc: string, i: number): { cp: number; next: number } | null {
  // doc[i] === '&'; returns {cp, next} or null.
  const semi = doc.indexOf(";", i);
  if (semi === -1 || semi - i > 32) return null;
  const body = doc.slice(i + 1, semi);
  let cp: number | null = null;
  if (body.startsWith("#")) {
    const num = body.startsWith("#x") || body.startsWith("#X")
      ? parseInt(body.slice(2), 16)
      : parseInt(body.slice(1), 10);
    if (Number.isFinite(num) && num > 0 && num <= 0x10ffff) cp = num;
  } else if (Object.prototype.hasOwnProperty.call(NAMED_ENTITIES, body)) {
    cp = (NAMED_ENTITIES[body] as string).codePointAt(0) as number;
  }
  return cp === null ? null : { cp, next: semi + 1 };
}

export interface LeafAlign {
  renderCharToSrc: Int32Array;
  rChars: string[];
  verbatim: boolean;
}

const isBlank = (doc: string, at: number): boolean => doc[at] === " " || doc[at] === "\t";

// Where the source line at `at` has the first of `rest`, the rendered
// characters from its start: after its indentation and quote signs. A sign of
// its own, written as such, is the last of them.
function afterPrefix(doc: string, at: number, end: number, rest: readonly string[]): number {
  let sign = at;
  let next = at;
  for (; next < end && (isBlank(doc, next) || doc[next] === ">"); next += 1) if (doc[next] === ">") sign = next;
  for (const char of rest) {
    if (char === ">") return doc[next] === "&" || doc[next] === "\\" ? next : sign;
    if (char !== " " && char !== "\t") break;
    if (next > at) next -= 1; // indentation that is shown
  }
  return next;
}

export function alignLeaf(
  doc: string,
  srcStart: number,
  srcEnd: number,
  rendered: string,
  decoded: boolean,
): LeafAlign {
  // Something of the source is not shown: around a line break that can be
  // spaces, and the prefix of a list item or a quote.
  const wrapped = doc.slice(srcStart, srcEnd) !== rendered;
  const rChars = codePoints(rendered);
  const renderCharToSrc = new Int32Array(rChars.length + 1);
  let verbatimFlag = true;
  let si = srcStart; // u16 cursor into doc
  let ri = 0; // rendered char index
  while (ri < rChars.length && si < srcEnd) {
    const rc = (rChars[ri] as string).codePointAt(0) as number;
    if (wrapped) {
      const from = si;
      if (rc === 10) while (si < srcEnd && isBlank(doc, si)) si += 1;
      else if ((ri > 0 ? rChars[ri - 1] : doc[si - 1]) === "\n") si = afterPrefix(doc, si, srcEnd, rChars.slice(ri, ri + 80));
      if (si !== from) verbatimFlag = false;
      if (si >= srcEnd) break;
    }
    const sc = doc.codePointAt(si) as number;
    // Entity disambiguation must WIN over plain equality on decoded
    // leaves: an entity that decodes to its own first char (&amp; and
    // &#38; both -> &) would otherwise fall into the sc === rc branch,
    // consume the bare `&`, and orphan the entity's tail bytes — every
    // later boundary then drifts into entity bytes (the walk advances
    // one src char per rendered char in the catch-all). On verbatim
    // leaves (nothing was decoded) a raw `&amp;` in code maps 1:1 via
    // plain equality, so the entity attempt is skipped there.
    const ent = decoded && sc === 38 /* & */ ? decodeEntityAt(doc, si) : null;
    if (ent && ent.cp === rc) {
      renderCharToSrc[ri] = si;
      si = ent.next;
      ri += 1;
      verbatimFlag = false;
    } else if (sc === rc) {
      renderCharToSrc[ri] = si;
      si += sc > 0xffff ? 2 : 1;
      ri += 1;
    } else if (sc === 92 /* \ */ && si + 1 < srcEnd && doc.codePointAt(si + 1) === rc) {
      renderCharToSrc[ri] = si + 1; // the escaped char's own offset
      si += 2 + (rc > 0xffff ? 1 : 0);
      ri += 1;
      verbatimFlag = false;
    } else {
      renderCharToSrc[ri] = si;
      si += sc > 0xffff ? 2 : 1;
      ri += 1;
      verbatimFlag = false;
    }
  }
  // Leftover rendered chars (source exhausted) clamp to srcEnd.
  for (; ri < rChars.length + 1; ri++) renderCharToSrc[ri] = Math.min(si, srcEnd);
  renderCharToSrc[rChars.length] = Math.min(Math.max(si, srcStart), srcEnd);
  return { renderCharToSrc, rChars, verbatim: verbatimFlag };
}

// alignLeaf for a code block inside a list or a quote, or an indented one:
// each rendered line is the end of its source line, whose beginning (the
// container's prefix) was dropped. A line that is not (a tab the parser cut
// in two) maps to the source line's start.
export function alignLines(doc: string, srcStart: number, srcEnd: number, rendered: string): LeafAlign {
  const rChars = codePoints(rendered);
  const renderCharToSrc = new Int32Array(rChars.length + 1);
  let ri = 0;
  let at = srcStart;
  for (const line of rendered.split("\n")) {
    const newline = doc.indexOf("\n", at);
    const lineEnd = newline === -1 ? srcEnd : Math.min(newline, srcEnd);
    const source = doc.slice(at, lineEnd);
    const found = source.endsWith(line) ? lineEnd - line.length : at;
    let within = 0;
    for (const char of line) {
      renderCharToSrc[ri] = Math.min(found + within, lineEnd);
      within += char.length;
      ri += 1;
    }
    if (ri < rChars.length) {
      renderCharToSrc[ri] = lineEnd; // the line break
      ri += 1;
    }
    at = Math.min(lineEnd + 1, srcEnd);
  }
  const last = rChars.at(-1);
  renderCharToSrc[rChars.length] =
    last === undefined ? srcStart : Math.min((renderCharToSrc[rChars.length - 1] as number) + last.length, srcEnd);
  return { renderCharToSrc, rChars, verbatim: false };
}

// Inverse lookup: source u16 offset -> rendered char index (monotone search).
export function renderedIndexForSrc(align: LeafAlign, srcU16: number): number {
  const map = align.renderCharToSrc;
  let lo = 0;
  let hi = map.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if ((map[mid] as number) <= srcU16) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

// --- the anchor engine -------------------------------------------------------------

// A RenderContext is built once per (canonical doc, rendered DOM) pair.
//
// leaves: ordered list of { node: Text, srcStart, srcEnd, align, block } —
// every text node the renderer emitted, with its source span (u16) and
// the nearest block-level ancestor (for drift notices / block rounding).
export interface RenderedLeaf {
  node: Text;
  srcStart: number;
  srcEnd: number;
  align: LeafAlign;
  block: Element;
}

export class RenderContext {
  readonly doc: string;
  readonly leaves: RenderedLeaf[];
  readonly nodeToLeaf: Map<Text, RenderedLeaf>;
  readonly units: UnitMaps;
  readonly docMap: DocMap;

  constructor(canonicalDoc: string, leaves: RenderedLeaf[]) {
    this.doc = canonicalDoc;
    this.leaves = leaves;
    this.nodeToLeaf = new Map(leaves.map((l) => [l.node, l]));
    this.units = buildUnitMaps(canonicalDoc);
    this.docMap = new DocMap(canonicalDoc);
  }

  // Resolve one selection boundary (container, offset — a DOM Range
  // endpoint) to a CHAR offset in the canonical doc. `side` is +1 for an
  // end boundary, -1 for a start boundary; used when snapping boundaries
  // that do not sit inside a tracked text node.
  boundaryToCharOffset(container: Node, offset: number, side: number): number {
    let leaf: RenderedLeaf | null = null;
    let localU16 = 0;
    if (container.nodeType === 3 /* TEXT */) {
      leaf = this.nodeToLeaf.get(container as Text) ?? null;
      localU16 = offset;
    }
    if (!leaf) {
      leaf = this.snapToLeaf(container, offset, side);
      localU16 = side < 0 ? 0 : leaf ? leaf.node.data.length : 0;
    }
    if (!leaf) return side < 0 ? 0 : this.units.charCount;
    const localChar = codePoints(leaf.node.data.slice(0, localU16)).length;
    const srcU16 = leaf.align.renderCharToSrc[
      Math.min(localChar, leaf.align.renderCharToSrc.length - 1)
    ] as number;
    return this.units.u16ToChar[srcU16] as number;
  }

  // Nearest tracked text leaf for a DOM point that is not inside a text
  // node: for a START boundary (side -1) the first leaf
  // containing-or-following the point (probe end >= point); for an END
  // boundary (side +1) the last leaf containing-or-preceding it (probe
  // start <= point).
  snapToLeaf(container: Node, offset: number, side: number): RenderedLeaf | null {
    const all = this.leaves;
    if (all.length === 0) return null;
    const doc = all[0]!.node.ownerDocument as Document;
    const probe = doc.createRange();
    const n = all.length;
    for (let i = 0; i < n; i++) {
      const leaf = all[side < 0 ? i : n - 1 - i] as RenderedLeaf;
      probe.selectNodeContents(leaf.node);
      const point = pointRange(doc, container, offset);
      // DOM Range boundary constants (Range.START_TO_START = 0,
      // Range.END_TO_START = 3) — literals so jsdom (no global Range in
      // the Node realm) and browsers behave identically.
      const relStart = probe.compareBoundaryPoints(0, point);
      const relEnd = probe.compareBoundaryPoints(3, point);
      if (side < 0 && relEnd >= 0) return leaf;
      if (side > 0 && relStart <= 0) return leaf;
    }
    return side < 0 ? (all[0] as RenderedLeaf) : (all[n - 1] as RenderedLeaf);
  }

  // Selection (a DOM Range) -> {from, to, src_text} in CLI semantics.
  // `to` is the exclusive end cursor, exactly like extract_anchor_text.
  // TCK-0099: `snapWords` (the composer's NEW selections only) widens a
  // boundary that falls mid-word to the word's edge and trims edge
  // whitespace — over the canonical SOURCE chars, after the boundary
  // mapping, so the stored anchor stays a plain [from, to) span the Rust
  // extraction agrees with (stored rows never re-snap).
  selectionToAnchor(
    range: Range,
    options: { snapWords?: boolean } = {},
  ): { from: string; to: string; src_text: string } {
    let startChar = this.boundaryToCharOffset(range.startContainer, range.startOffset, -1);
    let endChar = this.boundaryToCharOffset(range.endContainer, range.endOffset, +1);
    if (options.snapWords) [startChar, endChar] = this.snapToWords(startChar, Math.max(endChar, startChar));
    const from = this.docMap.anchorAt(startChar);
    const to = this.docMap.anchorAt(Math.max(endChar, startChar));
    return {
      from: formatAnchor(from),
      to: formatAnchor(to),
      src_text: extractAnchorText(this.doc, from, to),
    };
  }

  // TCK-0099: the word snap over CHAR offsets [start, end) of the
  // canonical doc. Edge whitespace trims first (a drag that grabbed the
  // trailing space anchors the word, not the gap); then a start whose
  // previous char continues the word walks back, and an end whose next
  // char continues it walks forward. Word chars are letters, digits and
  // combining marks; an apostrophe between two word chars joins
  // ("don't"). Markup is never a word char (`*`, `_`, `` ` ``, `[`, `&`,
  // `;`), so a snap cannot run into emphasis delimiters, link syntax or
  // entity tails. An all-whitespace span collapses to empty (no action).
  snapToWords(start: number, end: number): [number, number] {
    const total = this.units.charCount;
    const at = (i: number): string =>
      String.fromCodePoint(this.doc.codePointAt(this.units.charToU16[i] as number) as number);
    const word = (i: number): boolean => {
      if (i < 0 || i >= total) return false;
      const c = at(i);
      if (WORD_CHAR.test(c)) return true;
      return JOINER.test(c) && i > 0 && i + 1 < total && WORD_CHAR.test(at(i - 1)) && WORD_CHAR.test(at(i + 1));
    };
    let s = Math.max(0, Math.min(start, total));
    let e = Math.max(s, Math.min(end, total));
    while (s < e && /\s/u.test(at(s))) s += 1;
    while (e > s && /\s/u.test(at(e - 1))) e -= 1;
    if (s === e) return [s, s];
    while (s > 0 && word(s - 1) && word(s)) s -= 1;
    while (e < total && word(e - 1) && word(e)) e += 1;
    return [s, e];
  }

  // Overlay support: a stored {from, to} (anchor strings) -> the rendered
  // [leaf, startCharIdx, endCharIdx) pieces to wrap in a highlight element.
  anchorToPieces(fromRaw: string, toRaw: string): {
    pieces: Array<{ leaf: RenderedLeaf; rStart: number; rEnd: number }>;
    sChar: number;
    eChar: number;
  } {
    const from = parseAnchor(fromRaw);
    const to = parseAnchor(toRaw);
    const sChar = this.docMap.charOffsetOf(from);
    const eChar = Math.max(this.docMap.charOffsetOf(to), sChar);
    const sU16 = this.units.charToU16[sChar] as number;
    const eU16 = this.units.charToU16[eChar] as number;
    const pieces: Array<{ leaf: RenderedLeaf; rStart: number; rEnd: number }> = [];
    for (const leaf of this.leaves) {
      if (leaf.srcEnd <= sU16 || leaf.srcStart >= eU16) continue;
      const rStart = leaf.srcStart >= sU16 ? 0 : renderedIndexForSrc(leaf.align, sU16);
      let rEnd =
        leaf.srcEnd <= eU16
          ? leaf.align.rChars.length
          : renderedIndexForSrc(leaf.align, eU16);
      if (rEnd <= rStart) rEnd = rStart;
      pieces.push({ leaf, rStart, rEnd });
    }
    return { pieces, sChar, eChar };
  }
}

// TCK-0099: the word-snap alphabet (see RenderContext.snapToWords).
const WORD_CHAR = /[\p{L}\p{N}\p{M}]/u;
const JOINER = /['’]/u;

// A collapsed Range at (container, offset) for boundary comparisons.
function pointRange(doc: Document, container: Node, offset: number): Range {
  const point = doc.createRange();
  point.setStart(container, Math.min(offset, containerLength(container)));
  point.collapse(true);
  return point;
}

function containerLength(node: Node): number {
  if (node.nodeType === 3) return (node as Text).data.length;
  return node.childNodes.length;
}

// --- highlight / drift application (pure DOM, jsdom-friendly) -----------------------

export function applyHighlight(
  ctx: RenderContext,
  markFactory: () => Element,
  fromRaw: string,
  toRaw: string,
): Element[] {
  const { pieces } = ctx.anchorToPieces(fromRaw, toRaw);
  const marks: Element[] = [];
  for (const { leaf, rStart, rEnd } of pieces) {
    if (rEnd <= rStart) continue;
    const text = leaf.node.data;
    const u16Start = codePointSliceU16(text, rStart);
    const u16End = codePointSliceU16(text, rEnd);
    const mark = markFactory();
    leaf.node.splitText(u16End);
    const middle = leaf.node.splitText(u16Start);
    (leaf.node.parentNode as Node).insertBefore(mark, middle);
    mark.appendChild(middle);
    marks.push(mark);
  }
  return marks;
}

function codePointSliceU16(text: string, charIdx: number): number {
  let u = 0;
  let c = 0;
  while (u < text.length && c < charIdx) {
    u += (text.codePointAt(u) as number) > 0xffff ? 2 : 1;
    c += 1;
  }
  return u;
}

// Drifted rendering: NO highlight; an inline notice beside the block that
// contains (or follows) the stale `from` position.
export function applyDriftNotice(
  ctx: RenderContext,
  noticeFactory: (commentId: string, fromRaw: string, toRaw: string) => Element,
  fromRaw: string,
  toRaw: string,
  commentId: string,
): Element | null {
  const from = parseAnchor(fromRaw);
  const sChar = ctx.docMap.charOffsetOf(from);
  const sU16 = ctx.units.charToU16[sChar] as number;
  let block: Element | null = null;
  for (const leaf of ctx.leaves) {
    if (leaf.srcEnd > sU16) {
      block = leaf.block;
      break;
    }
  }
  const host = block ?? ctx.leaves[ctx.leaves.length - 1]?.block ?? null;
  if (!host) return null;
  const notice = noticeFactory(commentId, fromRaw, toRaw);
  (host.parentNode as Node).insertBefore(notice, host.nextSibling);
  return notice;
}
