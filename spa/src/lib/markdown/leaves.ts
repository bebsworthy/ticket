// Leaf extraction from an mdast (remark AST) — faithful TS port of
// spike/cm-remark/src/lib/leaves.mjs (ADR 0001 §3.1): the ordered list of
// rendered text leaves with their exact source spans (UTF-16 offsets into
// the CANONICALIZED doc).
//
// A "leaf" is a maximal run of rendered text whose source span is contiguous:
//   text       — verbatim span (escapes/entities inside are handled by the
//                aligner in anchor.ts)
//   inlineCode — the span between the backtick runs
//   code       — the span between the fence lines
//   html       — the raw span (rendered as-is)
//
// mdast position offsets (from remark/micromark) are UTF-16 code-unit
// indices into the parsed string; we parse the canonicalized doc, so they
// are offsets into the canonical doc. The spike's cross-check harness
// against the Rust CLI verifies this (incl. surrogate-pair cases).
//
// The mdast node type is deliberately structural/loose (hand-rolled): the
// port cares about `type`, `value`, `alt`, `position` and `children` —
// nothing else — and remark's own types would drag `@types/mdast` in for
// no runtime benefit.

export interface Point {
  offset?: number | null;
}

export interface MdnsNode {
  type: string;
  value?: string;
  alt?: string | null;
  url?: string | null;
  title?: string | null;
  lang?: string | null;
  depth?: number | null;
  ordered?: boolean | null;
  start?: number | null;
  align?: Array<"left" | "right" | "center" | null> | null;
  position?: { start?: Point; end?: Point } | null;
  children?: MdnsNode[] | null;
}

export type LeafKind = "text" | "inlineCode" | "code" | "html";

export interface LeafDesc {
  kind: LeafKind;
  srcStart: number;
  srcEnd: number;
  rendered: string;
}

function offset(point: Point | null | undefined): number | null {
  return point && typeof point.offset === "number" ? point.offset : null;
}

// Compute the interior source span of a fenced/indented code node.
function codeInterior(doc: string, node: MdnsNode): { srcStart: number; srcEnd: number } | null {
  const start = offset(node.position?.start);
  const end = offset(node.position?.end);
  if (start === null || end === null) return null;
  const slice = doc.slice(start, end);
  const nl = slice.indexOf("\n");
  const value = node.value ?? "";
  if (nl !== -1) {
    const interiorStart = start + nl + 1;
    if (doc.slice(interiorStart, interiorStart + value.length) === value) {
      return { srcStart: interiorStart, srcEnd: interiorStart + value.length };
    }
  }
  // Fallback: first occurrence of the value inside the node span.
  const at = doc.indexOf(value, start);
  if (at !== -1 && at + value.length <= end) {
    return { srcStart: at, srcEnd: at + value.length };
  }
  return null;
}

// Interior span of inline code (strip the backtick runs).
function inlineCodeInterior(doc: string, node: MdnsNode): { srcStart: number; srcEnd: number } {
  const start = offset(node.position?.start) as number;
  const end = offset(node.position?.end) as number;
  const slice = doc.slice(start, end);
  let ticks = 0;
  while (slice[ticks] === "`") ticks += 1;
  if (ticks > 0 && slice.endsWith("`".repeat(ticks)) && end - start >= 2 * ticks) {
    return { srcStart: start + ticks, srcEnd: end - ticks };
  }
  return { srcStart: start, srcEnd: end };
}

// Walk the mdast in document order collecting leaves. An image contributes
// no leaf: its alt text is an attribute, not a text node, so no comment can
// anchor inside it. That is expected, not a rendering problem, so it is
// counted in `unanchorable` rather than raised as a reader-facing warning
// (TCK-d8az).
export function extractLeaves(doc: string, tree: MdnsNode): { leaves: LeafDesc[]; unanchorable: number } {
  const leaves: LeafDesc[] = [];
  let unanchorable = 0;
  const walk = (node: MdnsNode | null | undefined): void => {
    if (!node || typeof node !== "object") return;
    if (node.type === "text") {
      const start = offset(node.position?.start);
      const end = offset(node.position?.end);
      if (start !== null && end !== null && end >= start) {
        leaves.push({ kind: "text", srcStart: start, srcEnd: end, rendered: node.value ?? "" });
      }
      return;
    }
    if (node.type === "inlineCode") {
      const span = inlineCodeInterior(doc, node);
      leaves.push({ kind: "inlineCode", ...span, rendered: node.value ?? "" });
      return;
    }
    if (node.type === "code") {
      const span = codeInterior(doc, node);
      if (span) leaves.push({ kind: "code", ...span, rendered: node.value ?? "" });
      return;
    }
    if (node.type === "html" || node.type === "inlineHtml") {
      const start = offset(node.position?.start);
      const end = offset(node.position?.end);
      if (start !== null && end !== null && end >= start) {
        leaves.push({ kind: "html", srcStart: start, srcEnd: end, rendered: node.value ?? "" });
      }
      return;
    }
    if (node.type === "image") {
      unanchorable += 1;
      return;
    }
    for (const child of node.children ?? []) walk(child);
  };
  for (const child of tree.children ?? []) walk(child);
  return { leaves, unanchorable };
}
