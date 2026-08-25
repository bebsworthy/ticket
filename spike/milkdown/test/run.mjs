// Headless tests for the Milkdown spike (node:test + jsdom): mounts the REAL
// milkdown editor (core + commonmark + gfm presets, the same setup the React
// app uses), then drives selections over its rendered DOM through posAtDOM →
// bridge → anchor core. No React in here (the React wrapper is UI sugar; the
// mapping path under test is editor + bridge + core).
import test from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { FIXTURE_MD } from '../src/lib/fixture.mjs';
import { createAnchorEditor } from '../src/lib/milkdown-anchor.mjs';
import { codePoints, parseAnchor } from '../src/lib/anchor.mjs';

// milkdown's core reads the GLOBAL document/window/addEventListener (browser
// assumption): install the jsdom realm on the Node globals once for the whole
// run — milkdown keeps async activity (rAF) alive past each test's end.
const dom = new JSDOM('<!doctype html><html><body><div id="editor"></div></body></html>', { pretendToBeVisual: true });
globalThis.document = dom.window.document;
globalThis.window = dom.window;
for (const key of ['Node', 'Element', 'HTMLElement', 'Text', 'MutationObserver',
  'DOMParser', 'CustomEvent', 'KeyboardEvent', 'MouseEvent', 'InputEvent',
  'CompositionEvent', 'Range', 'Selection']) {
  globalThis[key] = dom.window[key];
}
globalThis.getComputedStyle = dom.window.getComputedStyle.bind(dom.window);
globalThis.getSelection = dom.window.getSelection.bind(dom.window);
globalThis.addEventListener = dom.window.addEventListener.bind(dom.window);
globalThis.removeEventListener = dom.window.removeEventListener.bind(dom.window);
globalThis.dispatchEvent = dom.window.dispatchEvent.bind(dom.window);
globalThis.requestAnimationFrame = dom.window.requestAnimationFrame.bind(dom.window);
globalThis.cancelAnimationFrame = dom.window.cancelAnimationFrame.bind(dom.window);
// `navigator` is a getter-only global in Node 24 — skip it; jsdom's own
// window.navigator is what milkdown reads via `window`.

async function mount() {
  const document = dom.window.document;
  const root = document.getElementById('editor');
  root.replaceChildren();
  const app = await createAnchorEditor(FIXTURE_MD, root);
  return { document, root, ...app };
}

function u16ForChars(text, charCount) {
  let u = 0;
  let c = 0;
  while (u < text.length && c < charCount) {
    u += text.codePointAt(u) > 0xffff ? 2 : 1;
    c += 1;
  }
  return u;
}

// All DOM text nodes under the editor, in document order.
function textNodes(view) {
  const out = [];
  const walker = dom.window.document.createTreeWalker(view.dom, 4 /* NodeFilter.SHOW_TEXT */);
  let n = walker.nextNode();
  while (n) {
    out.push(n);
    n = walker.nextNode();
  }
  return out;
}

test('milkdown mounts and the bridge zips cleanly over the fixture', async () => {
  const { bridge, warnings } = await mount();
  assert.deepEqual(bridge.problems, [], `bridge problems: ${bridge.problems.join(' | ')}`);
  assert.ok(bridge.entries.length > 1000, `expected many stream entries, got ${bridge.entries.length}`);
  assert.deepEqual(warnings, []);
});

test('selection over milkdown DOM maps multibyte selections to exact spans', async () => {
  const { view, selectionToAnchor } = await mount();
  const nodes = textNodes(view);
  const find = (substr) => {
    const node = nodes.find((n) => n.data.includes(substr));
    assert.ok(node, `milkdown rendered text containing ${JSON.stringify(substr)}`);
    return node;
  };

  // Single astral emoji.
  const emojiNode = find('\u{1F600}');
  const chars = codePoints(emojiNode.data);
  const start = chars.findIndex((c) => c === '\u{1F600}');
  const got = selectionToAnchor({
    startContainer: emojiNode,
    startOffset: u16ForChars(emojiNode.data, start),
    endContainer: emojiNode,
    endOffset: u16ForChars(emojiNode.data, start + 1),
  });
  assert.equal(got.src_text, '\u{1F600}');
  const from = parseAnchor(got.from);
  const to = parseAnchor(got.to);
  assert.equal(to.char - from.char, 1, 'one astral char moves the cursor by exactly 1');

  // ZWJ family.
  const zwjNode = find('\u200D');
  const zchars = codePoints(zwjNode.data);
  const zs = zchars.findIndex((c) => c === '\u{1F468}');
  const zg = selectionToAnchor({
    startContainer: zwjNode,
    startOffset: u16ForChars(zwjNode.data, zs),
    endContainer: zwjNode,
    endOffset: u16ForChars(zwjNode.data, zs + 5),
  });
  assert.equal(codePoints(zg.src_text).length, 5);

  // Combining marks.
  const combNode = find('cafe\u0301');
  const cchars = codePoints(combNode.data);
  const cs = cchars.findIndex((c) => c === 'c');
  const cg = selectionToAnchor({
    startContainer: combNode,
    startOffset: u16ForChars(combNode.data, cs),
    endContainer: combNode,
    endOffset: u16ForChars(combNode.data, cs + 5),
  });
  assert.equal(cg.src_text, 'cafe\u0301');

  // Code fence interior (emoji inside the rust comment).
  const codeNode = find('fn canonicalize');
  const kchars = codePoints(codeNode.data);
  const ke = kchars.findIndex((c) => c === '\u{1F600}');
  const kg = selectionToAnchor({
    startContainer: codeNode,
    startOffset: u16ForChars(codeNode.data, ke),
    endContainer: codeNode,
    endOffset: u16ForChars(codeNode.data, ke + 1),
  });
  assert.equal(kg.src_text, '\u{1F600}');
});

test('overlay renders the demo span through the milkdown DOM', async () => {
  const { highlight, document } = await mount();
  const marks = highlight('L3-C1', 'L5-C46', () => {
    const m = document.createElement('mark');
    m.className = 'anchor-highlight';
    return m;
  });
  assert.ok(marks.length >= 1, 'demo span crosses at least one rendered piece');
  const joined = marks.map((m) => m.textContent).join('');
  assert.ok(joined.includes('Paragraph with'));
  assert.ok(joined.includes('The cat jumps on the table.'));
});

test('drift notice inserts without any highlight marks', async () => {
  const { driftNotice, view, document } = await mount();
  const notice = driftNotice('L3-C1', 'L5-C46', 'c-000123', (id, from, to) => {
    const aside = document.createElement('aside');
    aside.className = 'drift-notice';
    aside.textContent = `⚠ comment ${id} drifted — anchor stale (was ${from}→${to}); no highlight.`;
    return aside;
  });
  assert.ok(notice, 'notice created');
  assert.match(notice.textContent, /c-000123 drifted/);
  assert.equal(view.dom.querySelectorAll('mark').length, 0);
});
