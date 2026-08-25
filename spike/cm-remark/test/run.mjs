// Headless mapping tests (node:test + jsdom): exercise the SAME modules the
// browser app uses. Ground truth for byte-equality with the Rust CLI lives in
// crosscheck.mjs; these tests pin the JS-side invariants.
import test from 'node:test';
import assert from 'node:assert/strict';
import {
  canonicalizeDocument,
  parseAnchor,
  applyHighlight,
  applyDriftNotice,
} from '../src/lib/anchor.mjs';
import { codePoints } from '../src/lib/anchor.mjs';
import { CANON_CASES } from '../src/lib/fixture.mjs';
import { buildFixtureContext, mapLeafSelection } from './harness.mjs';

test('canonicalizeDocument mirrors hashes::canonicalize_document', () => {
  for (const { name, raw, expected } of CANON_CASES) {
    assert.equal(canonicalizeDocument(raw), expected, name);
  }
});

test('fixture renders with every leaf tracked and ordered', () => {
  const { ctx, warnings, doc } = buildFixtureContext();
  assert.deepEqual(warnings.filter((w) => w.startsWith('leaf consumption')), []);
  const leaves = ctx.leaves;
  assert.ok(leaves.length > 20, `expected many leaves, got ${leaves.length}`);
  let prevEnd = -1;
  for (const leaf of leaves) {
    assert.ok(leaf.srcStart >= prevEnd, 'leaves must be ordered and non-overlapping');
    assert.ok(leaf.srcEnd >= leaf.srcStart);
    prevEnd = leaf.srcEnd;
    const slice = doc.slice(leaf.srcStart, leaf.srcEnd);
    if (leaf.align.verbatim) {
      assert.equal(slice, leaf.node.data, 'verbatim leaf slice must equal rendered text');
    }
  }
});

test('selection inside every leaf maps to a span whose extraction is the selected text', () => {
  const { ctx } = buildFixtureContext();
  let verbatimChecked = 0;
  for (const leaf of ctx.leaves) {
    const n = codePoints(leaf.node.data).length;
    if (n < 4) continue;
    const cases = [
      [0, Math.min(n, 5)],
      [Math.max(0, n - 5), n],
      [1, n - 1],
    ];
    for (const [s, e] of cases) {
      const got = mapLeafSelection(ctx, leaf, s, e);
      const from = parseAnchor(got.from);
      const to = parseAnchor(got.to);
      assert.ok(from.line < to.line || (from.line === to.line && from.char <= to.char));
      assert.ok(got.src_text.length > 0);
      if (leaf.align.verbatim) {
        assert.equal(
          got.src_text,
          codePoints(leaf.node.data).slice(s, e).join(''),
          `verbatim leaf selection must extract the selected text (${got.from}→${got.to})`,
        );
        verbatimChecked += 1;
      }
    }
  }
  assert.ok(verbatimChecked > 30, `expected many verbatim checks, got ${verbatimChecked}`);
});

test('multibyte: emoji/CJK/combining selections count CHARS not UTF-16 units', () => {
  const { ctx } = buildFixtureContext();
  const emojiLeaf = ctx.leaves.find((l) => l.node.data.includes('\u{1F600}'));
  assert.ok(emojiLeaf, 'emoji leaf present');
  const chars = codePoints(emojiLeaf.node.data);
  const start = chars.findIndex((c) => c === '\u{1F600}');
  const got = mapLeafSelection(ctx, emojiLeaf, start, start + 1);
  // one astral char selected: extraction is exactly the emoji; a UTF-16
  // miscount would select two chars and shift the cursor by 2.
  assert.equal(got.src_text, '\u{1F600}');
  const from = parseAnchor(got.from);
  const to = parseAnchor(got.to);
  assert.equal(to.char - from.char, 1, 'cursor distance = 1 char on the same line');
  assert.equal(from.line, to.line);

  const zwj = ctx.leaves.find((l) => l.node.data.includes('\u200D'));
  assert.ok(zwj, 'ZWJ family leaf present');
  const zchars = codePoints(zwj.node.data);
  const zs = zchars.findIndex((c) => c === '\u{1F468}');
  const zg = mapLeafSelection(ctx, zwj, zs, zs + 5); // 👨 ZWJ 👩 ZWJ 👧 = 5 chars
  assert.equal(codePoints(zg.src_text).length, 5);
  assert.ok(zg.src_text.startsWith('\u{1F468}\u200D\u{1F469}\u200D\u{1F467}'));

  const combining = ctx.leaves.find((l) => l.node.data.includes('cafe\u0301'));
  assert.ok(combining, 'combining-mark leaf present');
  const cchars = codePoints(combining.node.data);
  const cs = cchars.findIndex((c) => c === 'c');
  const cg = mapLeafSelection(ctx, combining, cs, cs + 5); // c a f e U+0301 = 5 chars
  assert.equal(cg.src_text, 'cafe\u0301');
});

test('code fence interior maps to the chars between the fences', () => {
  const { ctx, doc } = buildFixtureContext();
  const codeLeaf = ctx.leaves.find((l) => l.node.data.includes('fn canonicalize'));
  assert.ok(codeLeaf, 'rust code leaf present');
  const slice = doc.slice(codeLeaf.srcStart, codeLeaf.srcEnd);
  assert.ok(!slice.includes('```'), 'interior must not include the fences');
  assert.ok(slice.startsWith('// canonicalize_document'));
  // select the emoji inside the code comment
  const chars = codePoints(codeLeaf.node.data);
  const es = chars.findIndex((c) => c === '\u{1F600}');
  const got = mapLeafSelection(ctx, codeLeaf, es, es + 1);
  assert.equal(got.src_text, '\u{1F600}');
});

test('table cell selections map into the right source cell', () => {
  const { ctx } = buildFixtureContext();
  const cellLeaf = ctx.leaves.find((l) => l.node.data.includes('Ticket id (TCK-NNNN)'));
  assert.ok(cellLeaf, 'table cell leaf present');
  const chars = codePoints(cellLeaf.node.data);
  const got = mapLeafSelection(ctx, cellLeaf, 0, chars.length);
  assert.equal(got.src_text, cellLeaf.node.data);
});

test('element-boundary selections snap to leaf bounds deterministically', () => {
  const { ctx, document, root } = buildFixtureContext();
  const paras = Array.from(root.querySelectorAll('p'));
  assert.ok(paras.length >= 3);
  const range = document.createRange();
  range.setStart(paras[0], 0); // element boundary, not a text node
  range.setEnd(paras[paras.length - 1], paras[paras.length - 1].childNodes.length);
  const got = ctx.selectionToAnchor(range);
  assert.ok(got.src_text.length > 10, 'snapped selection still extracts a full span');
  assert.ok(got.from.startsWith('L') && got.to.startsWith('L'));
});

test('overlay marks exactly the selected chars within a leaf', () => {
  const { ctx, document } = buildFixtureContext();
  const cellLeaf = ctx.leaves.find((l) => l.node.data.includes('Ticket id (TCK-NNNN)'));
  const chars = codePoints(cellLeaf.node.data);
  const inner = chars.slice(1, chars.length - 1).join(''); // drop "T" and ")"
  const fromChar = ctx.units.u16ToChar[cellLeaf.srcStart] + 1;
  const toChar = fromChar + inner.length;
  const fmt = (a) => `L${a.line}-C${a.char}`;
  const made = applyHighlight(ctx, () => document.createElement('mark'),
    fmt(ctx.docMap.anchorAt(fromChar)), fmt(ctx.docMap.anchorAt(toChar)));
  assert.equal(made.length, 1);
  assert.equal(made[0].textContent, inner);
});

test('overlay of a multi-leaf span marks each leaf with its exact slice', () => {
  const { ctx, document, doc } = buildFixtureContext();
  const cellLeaf = ctx.leaves.find((l) => l.node.data.includes('Ticket id (TCK-NNNN)'));
  const hashLeaf = ctx.leaves.find((l) => l.node.data.includes('anchors reference these'));
  const fromChar = ctx.units.u16ToChar[cellLeaf.srcStart];
  const toChar = ctx.units.u16ToChar[hashLeaf.srcEnd];
  const fmt = (a) => `L${a.line}-C${a.char}`;
  // Snapshot BEFORE applying: applyHighlight splits text nodes, so the leaf's
  // own data no longer holds the full text afterwards.
  const firstText = cellLeaf.node.data;
  const lastText = hashLeaf.node.data;
  const made = applyHighlight(ctx, () => document.createElement('mark'),
    fmt(ctx.docMap.anchorAt(fromChar)), fmt(ctx.docMap.anchorAt(toChar)));
  assert.ok(made.length >= 2, 'span crosses leaves: expected several marks');
  const expected = codePoints(doc).slice(fromChar, toChar).join('');
  for (const m of made) {
    // every mark's text appears verbatim in the canonical slice (rendered
    // text omits markdown syntax BETWEEN leaves, never inside a leaf).
    assert.ok(expected.includes(m.textContent), `mark text must be in slice: ${JSON.stringify(m.textContent)}`);
  }
  assert.equal(made[0].textContent, firstText);
  assert.equal(made[made.length - 1].textContent, lastText);
});

test('drifted rendering inserts an inline notice and no highlight', () => {
  const { ctx, document, root } = buildFixtureContext();
  const notice = applyDriftNotice(
    ctx,
    (id, from, to) => {
      const aside = document.createElement('aside');
      aside.className = 'drift-notice';
      aside.textContent = `comment ${id} drifted (${from}→${to})`;
      return aside;
    },
    'L3-C1',
    'L5-C46',
    'c-000123',
  );
  assert.ok(notice, 'notice created');
  assert.equal(root.querySelectorAll('mark').length, 0, 'no highlight in drifted mode');
  assert.match(notice.textContent, /c-000123 drifted/);
});

test('empty collapsed selection maps to from == to with empty src_text', () => {
  const { ctx } = buildFixtureContext();
  const leaf = ctx.leaves.find((l) => l.node.data.includes('The cat jumps'));
  const range = {
    startContainer: leaf.node,
    startOffset: 5,
    endContainer: leaf.node,
    endOffset: 5,
  };
  const got = ctx.selectionToAnchor(range);
  assert.equal(got.from, got.to);
  assert.equal(got.src_text, '');
});
