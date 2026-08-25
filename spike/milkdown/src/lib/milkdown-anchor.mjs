// Glue between the Milkdown editor and the anchor core (TCK-0022 spike 2).
//
// Flow: canonicalize the markdown (JS twin of hashes::canonicalize_document),
// parse it ourselves with remark (positions!), let Milkdown parse the same
// bytes into its ProseMirror doc, then zip the two document orders with
// bridge.mjs. A DOM selection over the editor resolves via ProseMirror's
// posAtDOM → bridge → source u16 offset → char-based L-C anchors.
//
// The bridge is valid for the loaded revision: once the user EDITS, source
// offsets drift (the known Milkdown caveat) and the host must rebuild or use
// incremental tracking — see the ADR's risk section.

import {
  Editor,
  rootCtx,
  defaultValueCtx,
  editorViewCtx,
} from '@milkdown/kit/core';
import { commonmark } from '@milkdown/kit/preset/commonmark';
import { gfm } from '@milkdown/kit/preset/gfm';
import { unified } from 'unified';
import remarkParse from 'remark-parse';
import remarkGfm from 'remark-gfm';
import {
  canonicalizeDocument,
  buildUnitMaps,
  DocMap,
  formatAnchor,
  extractAnchorText,
  parseAnchor,
  alignLeaf,
  codePoints,
} from './anchor.mjs';
import { extractLeaves } from './leaves.mjs';
import { buildBridge } from './bridge.mjs';

function u16OfChars(text, charCount) {
  let u = 0;
  let c = 0;
  while (u < text.length && c < charCount) {
    u += text.codePointAt(u) > 0xffff ? 2 : 1;
    c += 1;
  }
  return u;
}

// domAtPos returns the parent element (offset = child index) when the
// position sits at a node boundary: descend to the first text node at/after
// that boundary (the piece's rendered text begins exactly there).
function textNodeAt(view, pmPos) {
  const at = view.domAtPos(pmPos);
  if (at.node && at.node.nodeType === 3) return { node: at.node, offset: at.offset };
  if (!at.node) return null;
  const doc = at.node.ownerDocument;
  // find first following text node within the editor DOM
  const walker = doc.createTreeWalker(view.dom, 4 /* NodeFilter.SHOW_TEXT */);
  let n = walker.nextNode();
  while (n) {
    if (nodeIsAtOrAfter(n, at.node, at.offset)) return { node: n, offset: 0 };
    n = walker.nextNode();
  }
  return null;
}

function nodeIsAtOrAfter(textNode, boundaryElement, childOffset) {
  // The text node must be at or after the boundary position in doc order.
  const marker = boundaryElement.ownerDocument.createRange();
  marker.setStart(boundaryElement, childOffset);
  marker.collapse(true);
  const probe = boundaryElement.ownerDocument.createRange();
  probe.selectNodeContents(textNode);
  return probe.compareBoundaryPoints(0 /* START_TO_START */, marker) >= 0;
}

export async function createAnchorEditor(rawMarkdown, root) {
  const editor = await Editor.make()
    .config((ctx) => {
      ctx.set(rootCtx, root);
      ctx.set(defaultValueCtx, canonicalizeDocument(rawMarkdown));
    })
    .use(commonmark)
    .use(gfm)
    .create();
  const view = editor.action((ctx) => ctx.get(editorViewCtx));
  const api = attachAnchorAPI(view, rawMarkdown);
  return { editor, view, ...api };
}

// The anchor API over an ALREADY-CREATED milkdown view (the React binding
// creates the editor its own way; this attaches the same mapping path).
export function attachAnchorAPI(view, rawMarkdown) {
  const doc = canonicalizeDocument(rawMarkdown);
  const tree = unified().use(remarkParse).use(remarkGfm).parse(doc);
  const { leaves: descs, warnings } = extractLeaves(doc, tree);
  const leaves = descs.map((d) => ({
    ...d,
    align: alignLeaf(doc, d.srcStart, d.srcEnd, d.rendered),
  }));

  const bridge = buildBridge(leaves, view.state.doc);
  const units = buildUnitMaps(doc);
  const docMap = new DocMap(doc);

  // DOM Range → {from,to,src_text} in CLI semantics (to = exclusive cursor).
  const selectionToAnchor = (range) => {
    const startPm = view.posAtDOM(range.startContainer, range.startOffset);
    const endPm = view.posAtDOM(range.endContainer, range.endOffset);
    const sU16 = bridge.posToSrcU16(startPm, -1);
    const eU16 = bridge.posToSrcU16(endPm, +1);
    const sChar = units.u16ToChar[sU16];
    const eChar = Math.max(units.u16ToChar[eU16], sChar);
    const from = docMap.anchorAt(sChar);
    const to = docMap.anchorAt(eChar);
    return {
      from: formatAnchor(from),
      to: formatAnchor(to),
      src_text: extractAnchorText(doc, from, to),
    };
  };

  // Overlay: wrap the rendered chars of a stored span in highlight elements.
  // Demo-grade DOM wrapping (PM owns this DOM; production = a ProseMirror
  // Decoration plugin — see ADR integration sketch).
  const highlight = (fromRaw, toRaw, markFactory) => {
    const sChar = docMap.charOffsetOf(parseAnchor(fromRaw));
    const eChar = Math.max(docMap.charOffsetOf(parseAnchor(toRaw)), sChar);
    const pieces = bridge.piecesForRange(units.charToU16[sChar], units.charToU16[eChar]);
    const marks = [];
    // Apply in REVERSE document order with a fresh text-node lookup per
    // piece: each split changes DOM offsets, and ProseMirror's mutation
    // observer can rebuild between pieces (demo-grade; production uses a
    // Decoration plugin — see ADR).
    for (const { leaf, startChar, endChar } of [...pieces].reverse()) {
      try {
        const pmStart = bridge.pmPosForSrcU16(leaf.align.renderCharToSrc[startChar]);
        if (pmStart === null) continue;
        const at = textNodeAt(view, pmStart);
        if (!at) continue;
        const textNode = at.node;
        const localStart = at.offset;
        const lenU16 = u16OfChars(leaf.rendered, endChar) - u16OfChars(leaf.rendered, startChar);
        const localEnd = localStart + lenU16;
        textNode.splitText(localEnd);
        const middle = textNode.splitText(localStart);
        const mark = markFactory();
        textNode.parentNode.insertBefore(mark, middle);
        mark.appendChild(middle);
        marks.unshift(mark);
      } catch {
        // skip pieces the editor DOM no longer aligns with
      }
    }
    return marks;
  };

  // Drifted rendering: NO highlight, an inline notice beside the top-level
  // block containing (or following) the stale `from` position.
  const driftNotice = (fromRaw, toRaw, commentId, noticeFactory) => {
    const sChar = docMap.charOffsetOf(parseAnchor(fromRaw));
    const sU16 = units.charToU16[sChar];
    const pmPos = bridge.pmPosForSrcU16(sU16);
    if (pmPos === null) return null;
    const at = view.domAtPos(pmPos);
    let el = at.node;
    while (el && el.parentNode !== view.dom) el = el.parentNode;
    if (!el) el = view.dom;
    const notice = noticeFactory(commentId, fromRaw, toRaw);
    el.parentNode.insertBefore(notice, el.nextSibling);
    return notice;
  };

  return {
    doc,
    leaves,
    bridge,
    warnings,
    selectionToAnchor,
    highlight,
    driftNotice,
    codePoints,
  };
}
