// Leaf extraction from an mdast (remark AST): the ordered list of rendered
// text leaves with their exact source spans (UTF-16 offsets into the
// CANONICALIZED doc). Shared shape between the two spikes — the cm-remark
// renderer consumes it directly, the milkdown bridge zips it against the
// ProseMirror document's text nodes.
//
// A "leaf" is a maximal run of rendered text whose source span is contiguous:
//   text       — verbatim span (escapes/entities inside are handled by the
//                aligner in anchor.mjs)
//   inlineCode — the span between the backtick runs
//   code       — the span between the fence lines
//   html       — the raw span (rendered as-is)
//
// mdast position offsets (from remark/micromark) are UTF-16 code-unit indices
// into the parsed string; we parse the canonicalized doc, so they are offsets
// into the canonical doc. The cross-check harness against the Rust CLI is what
// verifies this (including surrogate-pair cases).

function offset(point) {
  return point && typeof point.offset === 'number' ? point.offset : null;
}

// Compute the interior source span of a fenced/indented code node.
function codeInterior(doc, node) {
  const start = offset(node.position?.start);
  const end = offset(node.position?.end);
  if (start === null || end === null) return null;
  const slice = doc.slice(start, end);
  const nl = slice.indexOf('\n');
  if (nl !== -1) {
    const interiorStart = start + nl + 1;
    if (doc.slice(interiorStart, interiorStart + node.value.length) === node.value) {
      return { srcStart: interiorStart, srcEnd: interiorStart + node.value.length };
    }
  }
  // Fallback: first occurrence of the value inside the node span.
  const at = doc.indexOf(node.value, start);
  if (at !== -1 && at + node.value.length <= end) {
    return { srcStart: at, srcEnd: at + node.value.length };
  }
  return null;
}

// Interior span of inline code (strip the backtick runs).
function inlineCodeInterior(doc, node) {
  const start = offset(node.position?.start);
  const end = offset(node.position?.end);
  if (start === null || end === null) return null;
  const slice = doc.slice(start, end);
  let ticks = 0;
  while (slice[ticks] === '`') ticks += 1;
  if (ticks > 0 && slice.endsWith('`'.repeat(ticks)) && end - start >= 2 * ticks) {
    return { srcStart: start + ticks, srcEnd: end - ticks };
  }
  return { srcStart: start, srcEnd: end };
}

// Walk the mdast in document order collecting leaves.
export function extractLeaves(doc, tree) {
  const leaves = [];
  const warnings = [];
  const walk = (node) => {
    if (!node || typeof node !== 'object') return;
    if (node.type === 'text') {
      const start = offset(node.position?.start);
      const end = offset(node.position?.end);
      if (start !== null && end !== null && end >= start) {
        leaves.push({ kind: 'text', srcStart: start, srcEnd: end, rendered: node.value });
      }
      return;
    }
    if (node.type === 'inlineCode') {
      const span = inlineCodeInterior(doc, node);
      if (span) leaves.push({ kind: 'inlineCode', ...span, rendered: node.value });
      return;
    }
    if (node.type === 'code') {
      const span = codeInterior(doc, node);
      if (span) leaves.push({ kind: 'code', ...span, rendered: node.value });
      return;
    }
    if (node.type === 'html' || node.type === 'inlineHtml') {
      const start = offset(node.position?.start);
      const end = offset(node.position?.end);
      if (start !== null && end !== null && end >= start) {
        leaves.push({ kind: 'html', srcStart: start, srcEnd: end, rendered: node.value });
      }
      return;
    }
    if (node.type === 'image') {
      warnings.push(`image alt text is not mappable: ${JSON.stringify(node.alt ?? '')}`);
      return;
    }
    for (const child of node.children ?? []) walk(child);
  };
  for (const child of tree.children ?? []) walk(child);
  return { leaves, warnings };
}
