// Cross-check harness (TCK-0022): proves the spike's selection→anchor mapping
// agrees byte-for-byte with the REAL Rust extraction — the built ticket binary
// drives comment add/list on a temp project holding the same fixture.
//
//   JS mapping (headless, jsdom)          Rust CLI (target/debug/ticket)
//   selection ──► {from,to,src_text} ──►  comment add --from --to --src-text
//                                          └─► extracted src_text must equal
//
// Also checks: JS canonicalize ≡ CLI spec set/get canonicalization, the
// mismatch-warning negative control, and the drift lifecycle.
//
// Run: node test/crosscheck.mjs   (see ADR evidence section for a run log)

import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync, readFileSync, copyFileSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import assert from 'node:assert/strict';

const BIN = process.env.TICKET_BIN ?? '/Users/boyd/wip/ticket/target/debug/ticket';
const REGISTRY = join(process.env.HOME, '.config/ticket/projects.toml');

import { canonicalizeDocument, codePoints } from '../src/lib/anchor.mjs';
import { FIXTURE_MD, CANON_CASES } from '../src/lib/fixture.mjs';
import { buildFixtureContext, mapLeafSelection } from './harness.mjs';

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

// Deterministic PRNG so the fuzz set is reproducible.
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

const { ctx } = buildFixtureContext();
const leaves = ctx.leaves;

// Golden cases: {name, from: [leaf, charIdx], to: [leaf, charIdx]} — char
// indices are code points, matching CLI anchor semantics.
function leafBy(substr) {
  const leaf = leaves.find((l) => l.node.data.includes(substr));
  assert.ok(leaf, `fixture leaf containing ${JSON.stringify(substr)} not found`);
  return leaf;
}
const len = (l) => codePoints(l.node.data).length;
const charAt = (l, cp) => codePoints(l.node.data).findIndex((c) => c === cp);

const golden = [];
{
  const h1 = leafBy('anchored-comment editor spike');
  golden.push({ name: 'heading full line', a: [h1, 0], b: [h1, len(h1)] });

  const esc = leafBy('an escape');
  const es = charAt(esc, '*') - 1; // include the leading backslash
  const ee = codePoints(esc.node.data).lastIndexOf('*') + 1;
  golden.push({ name: 'escape sequence span (non-verbatim)', a: [esc, es], b: [esc, ee] });

  const ent = leafBy('an entity');
  const amp = charAt(ent, '&');
  golden.push({ name: 'entity &amp; decodes to & in render', a: [ent, amp - 1], b: [ent, amp + 2] });

  const emoji = leafBy('astral');
  const e1 = charAt(emoji, '\u{1F600}');
  golden.push({ name: 'single astral emoji (surrogate pair)', a: [emoji, e1], b: [emoji, e1 + 1] });

  const zwj = leafBy('ZWJ');
  const zs = charAt(zwj, '\u{1F468}');
  golden.push({ name: 'ZWJ family (5 chars)', a: [zwj, zs], b: [zwj, zs + 5] });

  const flag = leafBy('regional');
  const fs = charAt(flag, '\u{1F1F3}');
  golden.push({ name: 'regional-indicator flag (2 chars)', a: [flag, fs], b: [flag, fs + 2] });

  const comb = leafBy('combining acute');
  const cs = charAt(comb, 'c');
  golden.push({ name: 'combining mark sequence', a: [comb, cs], b: [comb, cs + 5] });

  const cjk = leafBy('multibyte');
  const js = charAt(cjk, '\u9879');
  golden.push({ name: 'CJK run', a: [cjk, js], b: [cjk, js + 4] });

  const longLine = leafBy('The cat jumps on the table. The cat jumps');
  golden.push({ name: 'long line chars 100..350 window', a: [longLine, 100], b: [longLine, Math.min(350, len(longLine))] });
  golden.push({ name: 'long line full (to end cursor)', a: [longLine, 0], b: [longLine, len(longLine)] });

  const code = leafBy('fn canonicalize');
  const ce = charAt(code, '\u{1F600}');
  golden.push({ name: 'emoji inside rust code comment', a: [code, ce - 12], b: [code, ce + 1] });

  const cell = leafBy('Ticket id (TCK-NNNN)');
  golden.push({ name: 'table cell interior', a: [cell, 1], b: [cell, len(cell) - 1] });

  const hard = leafBy('hard break');
  golden.push({ name: 'hard-break paragraph prefix', a: [hard, 0], b: [hard, len(hard)] });

  const para = leafBy('Paragraph with');
  golden.push({ name: 'cross-leaf: text→bold→text', a: [para, 0], b: [para, len(para)] });

  const c1 = leafBy('contains multibyte');
  const c2 = leafBy('astral');
  golden.push({ name: 'cross-block: CJK bullet → emoji bullet', a: [c1, len(c1) - 6], b: [c2, 12] });
}

function u16(text, charCount) {
  let u = 0;
  let c = 0;
  while (u < text.length && c < charCount) {
    u += text.codePointAt(u) > 0xffff ? 2 : 1;
    c += 1;
  }
  return u;
}

function mapCase({ a, b }) {
  const [la, sa] = a;
  const [lb, sb] = b;
  return ctx.selectionToAnchor({
    startContainer: la.node,
    startOffset: u16(la.node.data, sa),
    endContainer: lb.node,
    endOffset: u16(lb.node.data, sb),
  });
}

// ---- the harness -----------------------------------------------------------------

const projDir = mkdtempSync(join(tmpdir(), 'tck0022-crosscheck-'));
const registryBackup = existsSync(REGISTRY) ? join(projDir, 'registry-backup.toml') : null;
if (registryBackup) copyFileSync(REGISTRY, registryBackup);
let failures = 0;
let passed = 0;
const rows = [];

try {
  runJson(['init', 'SPK', '--json', '--path', projDir], projDir);
  const created = runJson(['task', 'new', 'Spike fixture', '--json'], projDir);
  const id = created.data.id;

  // 1. Canonicalizer parity: what the CLI stores vs our JS twin.
  writeFileSync(join(projDir, 'fixture.md'), canonicalizeDocument(FIXTURE_MD), 'utf8');
  runJson(['task', id, 'spec', 'set', '--json'], projDir, canonicalizeDocument(FIXTURE_MD));
  let canonOk = 0;
  let canonRan = 0;
  for (const { name, raw, expected } of CANON_CASES) {
    if (expected === '') {
      // The CLI refuses to store an empty document (empty-input guard), so
      // the empty canonical form is JS-only; run.mjs pins it.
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

  // Restore the real fixture for the anchor cases.
  runJson(['task', id, 'spec', 'set', '--json'], projDir, canonicalizeDocument(FIXTURE_MD));

  // 2. Golden + fuzz anchor cases vs the Rust extraction.
  const cases = golden.map((entry) => ({ name: entry.name, anchor: mapCase(entry) }));
  const rand = mulberry32(0xc0ffee);
  const fuzzCount = 40;
  for (let k = 0; k < fuzzCount; k++) {
    const leaf = leaves[Math.floor(rand() * leaves.length)];
    const n = len(leaf);
    if (n < 2) continue;
    const s = Math.floor(rand() * (n - 1));
    const e = Math.min(n, s + 1 + Math.floor(rand() * (n - s)));
    cases.push({ name: `fuzz#${k}`, anchor: mapLeafSelection(ctx, leaf, s, e) });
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

  // 3. Negative control: a WRONG src-text must trigger the warning (proves the
  //    comparison above is not vacuous).
  {
    const res = runJson([
      'task', id, 'comment', 'add', '--json',
      '--target', 'spec', '--from', 'L1-C1', '--to', 'L1-C5', '--src-text', 'WRONG',
    ], projDir, 'negative control\n');
    assert.ok(res.data.warning, 'negative control must warn');
    rows.push(['negative control (wrong --src-text)', 'warns as expected', res.data.src_text]);
  }

  // 4. Drift lifecycle: fresh comment not drifted; after spec set (changed
  //    doc) the read-time drifted flag flips (SSE/`drifted` rendering input).
  {
    const fresh = runJson([
      'task', id, 'comment', 'add', '--json',
      '--target', 'spec', '--from', 'L3-C1', '--to', 'L5-C46',
    ], projDir, 'drift probe\n');
    const cid = fresh.data.id;
    assert.equal(fresh.data.drifted, false);
    // A pure append would be re-anchored by design (TCK-0014 exact phase) —
    // drift needs a document where the quote no longer matches.
    runJson(['task', id, 'spec', 'set', '--json'], projDir,
      'completely different document\n');
    const list = runJson(['task', id, 'comment', 'list', '--json', '--all'], projDir);
    const row = list.data.rows.find((r) => r.id === cid);
    assert.ok(row && row.drifted === true, 'comment must read as drifted after the doc changed');
    rows.push(['drift lifecycle', 'drifted=true after edit', cid]);
  }

  // ---- report -------------------------------------------------------------------
  const width = Math.max(...rows.map((r) => r[0].length));
  for (const [name, verdict, detail] of rows) {
    console.log(`${name.padEnd(width)}  ${verdict.padEnd(14)} ${detail}`);
  }
  console.log('---');
  console.log(`cross-check: ${passed + canonRan + 1} passed, ${failures} failed (${golden.length} golden + ${passed - golden.length} fuzz, seed 0xc0ffee)`);
  if (failures > 0) process.exitCode = 1;
} finally {
  // Restore the registry snapshot BEFORE deleting the temp dir (the backup
  // lives inside it) — this removes the SPK entry the temp `init` added.
  if (registryBackup && existsSync(registryBackup)) {
    writeFileSync(REGISTRY, readFileSync(registryBackup, 'utf8'), 'utf8');
  }
  rmSync(projDir, { recursive: true, force: true });
}
