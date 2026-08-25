// Cross-check harness for the Milkdown spike (TCK-0022): the same protocol as
// spike/cm-remark's crosscheck — JS selection→anchor (here through the REAL
// milkdown editor mounted headlessly in jsdom, DOM selection → posAtDOM →
// bridge → core) vs the REAL Rust extraction via the built ticket binary on a
// temp project holding the same fixture. Byte-for-byte or bust.
//
// Run: node test/crosscheck.mjs

import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync, readFileSync, copyFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import assert from 'node:assert/strict';

const BIN = process.env.TICKET_BIN ?? '/Users/boyd/wip/ticket/target/debug/ticket';
const REGISTRY = join(process.env.HOME, '.config/ticket/projects.toml');

import { JSDOM } from 'jsdom';
import { canonicalizeDocument, codePoints } from '../src/lib/anchor.mjs';
import { FIXTURE_MD, CANON_CASES } from '../src/lib/fixture.mjs';
import { createAnchorEditor } from '../src/lib/milkdown-anchor.mjs';

// milkdown core reads the GLOBAL document/window (browser assumption).
const dom = new JSDOM('<!doctype html><html><body><div id="editor"></div></body></html>', { pretendToBeVisual: true });
globalThis.document = dom.window.document;
globalThis.window = dom.window;
for (const k of ['Node', 'Element', 'HTMLElement', 'Text', 'MutationObserver', 'DOMParser',
  'CustomEvent', 'KeyboardEvent', 'MouseEvent', 'InputEvent', 'CompositionEvent', 'Range', 'Selection']) {
  globalThis[k] = dom.window[k];
}
globalThis.getComputedStyle = dom.window.getComputedStyle.bind(dom.window);
globalThis.getSelection = dom.window.getSelection.bind(dom.window);
globalThis.addEventListener = dom.window.addEventListener.bind(dom.window);
globalThis.removeEventListener = dom.window.removeEventListener.bind(dom.window);
globalThis.dispatchEvent = dom.window.dispatchEvent.bind(dom.window);
globalThis.requestAnimationFrame = dom.window.requestAnimationFrame.bind(dom.window);
globalThis.cancelAnimationFrame = dom.window.cancelAnimationFrame.bind(dom.window);

function run(args, cwd, input = '') {
  const res = spawnSync(BIN, args, { cwd, input, encoding: 'utf8' });
  if (res.error) throw res.error;
  return { status: res.status, stdout: res.stdout, stderr: res.stderr };
}

function runJson(args, cwd, input = '') {
  const res = run(args, cwd, input);
  assert.equal(
    res.status,
    0,
    `CLI failed: ticket ${args.join(' ')}\nstderr: ${res.stderr}\nstdout: ${res.stdout}`,
  );
  const start = res.stdout.indexOf('{');
  assert.ok(start !== -1, `no JSON in output: ${res.stdout}`);
  return JSON.parse(res.stdout.slice(start));
}

function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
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

// Mount the editor; collect its DOM text nodes for synthetic selections.
const root = dom.window.document.getElementById('editor');
const app = await createAnchorEditor(FIXTURE_MD, root);
assert.deepEqual(app.bridge.problems, [], `bridge problems: ${app.bridge.problems.join(' | ')}`);
const textNodes = [];
{
  const walker = dom.window.document.createTreeWalker(app.view.dom, 4 /* SHOW_TEXT */);
  let n = walker.nextNode();
  while (n) {
    if (n.data.length > 0) textNodes.push(n);
    n = walker.nextNode();
  }
}
assert.ok(textNodes.length > 20, `expected milkdown text nodes, got ${textNodes.length}`);

const nodeWith = (substr) => {
  const node = textNodes.find((n) => n.data.includes(substr));
  assert.ok(node, `milkdown DOM text containing ${JSON.stringify(substr)} not found`);
  return node;
};

const mapOnNode = (node, startChar, endChar) => app.selectionToAnchor({
  startContainer: node,
  startOffset: u16ForChars(node.data, startChar),
  endContainer: node,
  endOffset: u16ForChars(node.data, endChar),
});

const charAt = (node, cp) => codePoints(node.data).findIndex((c) => c === cp);
const lenOf = (node) => codePoints(node.data).length;

// Golden cases over the milkdown-rendered DOM.
const golden = [];
{
  const h1 = nodeWith('anchored-comment editor spike');
  golden.push(['heading full line', h1, 0, lenOf(h1)]);

  const esc = nodeWith('an escape');
  const es = charAt(esc, '*') - 1;
  const ee = codePoints(esc.data).lastIndexOf('*') + 1;
  golden.push(['escape sequence span (non-verbatim)', esc, es, ee]);

  const ent = nodeWith('an entity');
  const amp = charAt(ent, '&');
  golden.push(['entity &amp; decodes to & in render', ent, amp - 1, amp + 2]);

  const emoji = nodeWith('astral');
  const e1 = charAt(emoji, '\u{1F600}');
  golden.push(['single astral emoji (surrogate pair)', emoji, e1, e1 + 1]);

  const zwj = nodeWith('ZWJ');
  const zs = charAt(zwj, '\u{1F468}');
  golden.push(['ZWJ family (5 chars)', zwj, zs, zs + 5]);

  const flag = nodeWith('regional');
  const fs = charAt(flag, '\u{1F1F3}');
  golden.push(['regional-indicator flag (2 chars)', flag, fs, fs + 2]);

  const comb = nodeWith('combining acute');
  const cs = charAt(comb, 'c');
  golden.push(['combining mark sequence', comb, cs, cs + 5]);

  const cjk = nodeWith('multibyte');
  const js = charAt(cjk, '\u9879');
  golden.push(['CJK run', cjk, js, js + 4]);

  const longLine = nodeWith('The cat jumps on the table. The cat jumps');
  golden.push(['long line chars 100..350 window', longLine, 100, Math.min(350, lenOf(longLine))]);
  golden.push(['long line full (to end cursor)', longLine, 0, lenOf(longLine)]);

  const code = nodeWith('fn canonicalize');
  const ce = charAt(code, '\u{1F600}');
  golden.push(['emoji inside rust code comment', code, ce - 12, ce + 1]);

  const cell = nodeWith('Ticket id (TCK-NNNN)');
  golden.push(['table cell interior', cell, 1, lenOf(cell) - 1]);

  const hard = nodeWith('hard break');
  golden.push(['hard-break paragraph prefix', hard, 0, lenOf(hard)]);

  const c1 = nodeWith('contains multibyte');
  const c2 = nodeWith('astral');
  golden.push(['cross-block: CJK bullet → emoji bullet (multi-node)', c1, lenOf(c1) - 6, null, c2, 12]);
}

// ---- the harness -----------------------------------------------------------------

const projDir = mkdtempSync(join(tmpdir(), 'tck0022-crosscheck-milkdown-'));
const registryBackup = existsSync(REGISTRY) ? join(projDir, 'registry-backup.toml') : null;
if (registryBackup) copyFileSync(REGISTRY, registryBackup);
let failures = 0;
let passed = 0;
const rows = [];

try {
  runJson(['init', 'SPK', '--json', '--path', projDir], projDir);
  const created = runJson(['task', 'new', 'Spike fixture', '--json'], projDir);
  const id = created.data.id;

  writeFileSync(join(projDir, 'fixture.md'), canonicalizeDocument(FIXTURE_MD), 'utf8');
  runJson(['task', id, 'spec', 'set', '--json'], projDir, canonicalizeDocument(FIXTURE_MD));

  // Canonicalizer parity (same check as the cm-remark spike).
  let canonOk = 0;
  let canonRan = 0;
  for (const { name, raw, expected } of CANON_CASES) {
    if (expected === '') {
      rows.push([`canon: ${name}`, 'js-only', 'CLI refuses empty docs']);
      continue;
    }
    canonRan += 1;
    runJson(['task', id, 'spec', 'set', '--json'], projDir, raw);
    const stored = run(['task', id, 'spec', 'get'], projDir).stdout;
    const js = canonicalizeDocument(raw);
    const ok = stored === js && js === expected;
    rows.push([`canon: ${name}`, ok ? 'byte-equal' : 'MISMATCH', '']);
    ok ? canonOk++ : failures++;
  }
  assert.ok(canonOk === canonRan, 'canonicalizer parity failed');
  runJson(['task', id, 'spec', 'set', '--json'], projDir, canonicalizeDocument(FIXTURE_MD));

  // Golden + fuzz cases.
  const cases = [];
  for (const g of golden) {
    const [name, aNode, aChar, bChar, bNode, bChar2] = g;
    const anchor = bNode
      ? app.selectionToAnchor({
        startContainer: aNode,
        startOffset: u16ForChars(aNode.data, aChar),
        endContainer: bNode,
        endOffset: u16ForChars(bNode.data, bChar2),
      })
      : mapOnNode(aNode, aChar, bChar);
    cases.push({ name, anchor });
  }
  const rand = mulberry32(0xC0FFEE);
  const fuzzCount = 40;
  for (let k = 0; k < fuzzCount; k++) {
    const node = textNodes[Math.floor(rand() * textNodes.length)];
    const n = lenOf(node);
    if (n < 2) continue;
    const s = Math.floor(rand() * (n - 1));
    const e = Math.min(n, s + 1 + Math.floor(rand() * (n - s)));
    cases.push({ name: `fuzz#${k}`, anchor: mapOnNode(node, s, e) });
  }

  for (const { name, anchor } of cases) {
    const res = runJson([
      'task', id, 'comment', 'add', '--json',
      '--target', 'spec',
      '--from', anchor.from,
      '--to', anchor.to,
      '--src-text', anchor.src_text,
    ], projDir, 'crosscheck probe\n');
    const d = res.data;
    const ok = d.from === anchor.from && d.to === anchor.to
      && d.src_text === anchor.src_text && d.warning === undefined;
    if (ok) {
      passed++;
      rows.push([name, 'byte-equal', `${anchor.from}→${anchor.to}`]);
    } else {
      failures++;
      rows.push([
        name,
        'MISMATCH',
        `js=${JSON.stringify(anchor)} rust=${JSON.stringify({ from: d.from, to: d.to, src_text: d.src_text })}`,
      ]);
    }
  }

  // Negative control + drift lifecycle.
  {
    const res = runJson([
      'task', id, 'comment', 'add', '--json',
      '--target', 'spec', '--from', 'L1-C1', '--to', 'L1-C5', '--src-text', 'WRONG',
    ], projDir, 'negative control\n');
    assert.ok(res.data.warning, 'negative control must warn');
    rows.push(['negative control (wrong --src-text)', 'warns as expected', res.data.src_text]);
  }
  {
    const fresh = runJson([
      'task', id, 'comment', 'add', '--json',
      '--target', 'spec', '--from', 'L3-C1', '--to', 'L5-C46',
    ], projDir, 'drift probe\n');
    const cid = fresh.data.id;
    assert.equal(fresh.data.drifted, false);
    runJson(['task', id, 'spec', 'set', '--json'], projDir, 'completely different document\n');
    const list = runJson(['task', id, 'comment', 'list', '--json', '--all'], projDir);
    const row = list.data.rows.find((r) => r.id === cid);
    assert.ok(row && row.drifted === true, 'comment must read as drifted after the doc changed');
    rows.push(['drift lifecycle', 'drifted=true after edit', cid]);
  }

  const width = Math.max(...rows.map((r) => r[0].length));
  for (const [name, verdict, detail] of rows) {
    console.log(`${name.padEnd(width)}  ${verdict.padEnd(14)} ${detail}`);
  }
  console.log('---');
  console.log(`cross-check (milkdown): ${passed + canonRan + 1} passed, ${failures} failed (${golden.length} golden + ${passed - golden.length} fuzz, seed 0xC0FFEE)`);
  if (failures > 0) process.exitCode = 1;
} finally {
  if (registryBackup && existsSync(registryBackup)) {
    writeFileSync(REGISTRY, readFileSync(registryBackup, 'utf8'), 'utf8');
  }
  rmSync(projDir, { recursive: true, force: true });
}
