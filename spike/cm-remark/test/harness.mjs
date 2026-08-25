// Shared headless harness: builds the rendered fixture in jsdom exactly the way
// the browser app does (same modules, no code fork) and exposes helpers to
// synthesize DOM selections and map them to anchors.
import { JSDOM } from 'jsdom';
import { FIXTURE_MD } from '../src/lib/fixture.mjs';
import { renderDocument } from '../src/lib/render.mjs';
import { RenderContext } from '../src/lib/anchor.mjs';

export function buildFixtureContext() {
  const dom = new JSDOM('<!doctype html><html><body><div id="host"></div></body></html>');
  const document = dom.window.document;
  const host = document.getElementById('host');
  const { root, doc, leaves, warnings } = renderDocument(FIXTURE_MD, document);
  host.appendChild(root);
  const ctx = new RenderContext(doc, leaves);
  return { dom, document, host, root, doc, ctx, warnings };
}

// UTF-16 offset of the first `count` chars (code points) of a string.
export function u16ForChars(text, charCount) {
  let u = 0;
  let c = 0;
  while (u < text.length && c < charCount) {
    u += text.codePointAt(u) > 0xffff ? 2 : 1;
    c += 1;
  }
  return u;
}

// Synthesize a DOM selection over a leaf: [startChar, endChar) in code points
// of the leaf's rendered text.
export function rangeOnLeaf(document, leaf, startChar, endChar) {
  const range = document.createRange();
  range.setStart(leaf.node, u16ForChars(leaf.node.data, startChar));
  range.setEnd(leaf.node, u16ForChars(leaf.node.data, endChar));
  return range;
}

export function mapLeafSelection(ctx, leaf, startChar, endChar) {
  return ctx.selectionToAnchor({
    startContainer: leaf.node,
    startOffset: u16ForChars(leaf.node.data, startChar),
    endContainer: leaf.node,
    endOffset: u16ForChars(leaf.node.data, endChar),
  });
}

export { FIXTURE_MD };
