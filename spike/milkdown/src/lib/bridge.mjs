// ProseMirror ↔ source-offset bridge for the Milkdown spike (TCK-0022).
//
// The evaluation focus demands a DETERMINISTIC AST-position ↔ source-offset
// converter for any editor whose selection lives in a transformed AST. This
// module is that converter for the Milkdown/ProseMirror path.
//
// Why a character walk and not a node-for-node zip: remark merges
// soft-line-broken source lines into ONE mdast text node (value contains the
// "\n"), while Milkdown's ProseMirror document splits them at break nodes —
// node shapes do not align 1:1, but the RENDERED CHARACTER SEQUENCES do.
// Both sides are flattened (soft-break newlines dropped on both sides), then
// walked char-by-char with equality verification; every verified char gets a
// three-way link:  mdast leaf + char index  ↔  stream  ↔  PM text node + u16.
// Source offsets come from the leaf's aligner (anchor.mjs). Any inequality is
// reported in `problems` — mapping degrades loudly, never silently.

import { codePoints } from './anchor.mjs';

function subOfText(text) {
  const chars = codePoints(text);
  const subs = [];
  let start = 0;
  for (let i = 0; i <= chars.length; i++) {
    if (i === chars.length || chars[i] === '\n') {
      if (i > start) subs.push({ startChar: start, charCount: i - start, text: chars.slice(start, i).join('') });
      start = i + 1; // the newline belongs to no sub (the Rust LineSpan rule)
    }
  }
  return subs;
}

function u16OfChars(text, charCount) {
  let u = 0;
  let c = 0;
  while (u < text.length && c < charCount) {
    u += text.codePointAt(u) > 0xffff ? 2 : 1;
    c += 1;
  }
  return u;
}

export function buildBridge(mdastLeaves, pmDoc) {
  const problems = [];

  // Source side: subleaves with char windows into their leaf's rendered text.
  const aSubs = [];
  for (const leaf of mdastLeaves) {
    for (const s of subOfText(leaf.rendered)) {
      aSubs.push({ leaf, startChar: s.startChar, charCount: s.charCount, text: s.text });
    }
  }

  // Milkdown side: PM text segments split at newlines, PM positions kept.
  const bSubs = [];
  pmDoc.descendants((node, pos) => {
    if (node.isText && node.text.length > 0) {
      let u16 = 0;
      for (const s of subOfText(node.text)) {
        bSubs.push({ pos: pos + u16, text: s.text });
        u16 += s.text.length + 1; // + the dropped newline
      }
    }
    return true;
  });

  // Char-by-char verified walk.
  const entries = []; // {leaf, charIdx, pmPos} in stream order
  let ai = 0; // aSub cursor
  let bi = 0; // bSub cursor
  let aOff = 0; // char offset within current aSub
  let bOff = 0; // char offset within current bSub
  let aChars = null;
  let bChars = null;
  let bad = 0;
  const nextA = () => {
    aOff += 1;
    if (aOff >= aSubs[ai].charCount) {
      ai += 1;
      aOff = 0;
      aChars = null;
    }
  };
  const nextB = () => {
    bOff += 1;
    if (bOff >= codePoints(bSubs[bi].text).length) {
      bi += 1;
      bOff = 0;
      bChars = null;
    }
  };
  while (ai < aSubs.length && bi < bSubs.length) {
    if (!aChars) aChars = codePoints(aSubs[ai].text);
    if (!bChars) bChars = codePoints(bSubs[bi].text);
    const aCp = aChars[aOff];
    const bCp = bChars[bOff];
    if (aCp === bCp) {
      entries.push({
        leaf: aSubs[ai].leaf,
        charIdx: aSubs[ai].startChar + aOff,
        pmPos: bSubs[bi].pos + u16OfChars(bSubs[bi].text, bOff),
      });
      nextA();
      nextB();
    } else {
      bad += 1;
      if (problems.length < 10) {
        problems.push(
          `stream mismatch near ${JSON.stringify(aSubs[ai].text.slice(0, 20))}: ${JSON.stringify(aCp)} != ${JSON.stringify(bCp)}`,
        );
      }
      nextA();
      nextB();
    }
  }
  if (ai < aSubs.length || bi < bSubs.length) {
    problems.push(`streams exhausted at different lengths: source subs left ${aSubs.length - ai}, pm subs left ${bSubs.length - bi}`);
  }
  if (bad > 0) problems.push(`${bad} unverified chars (mapped best-effort)`);

  // PM pos (+side) → source u16 offset. Entries are in stream (document)
  // order, so PM positions are ascending.
  const posToSrcU16 = (pos, side) => {
    if (entries.length === 0) return null;
    if (side < 0) {
      for (const e of entries) {
        if (e.pmPos >= pos) return e.leaf.align.renderCharToSrc[e.charIdx];
      }
      const last = entries[entries.length - 1];
      return last.leaf.align.renderCharToSrc[last.charIdx];
    }
    let out = entries[0];
    for (const e of entries) {
      if (e.pmPos <= pos) out = e;
      else break;
    }
    return out.leaf.align.renderCharToSrc[out.charIdx];
  };

  // Source u16 → PM pos (for overlays / drift notices).
  const pmPosForSrcU16 = (srcU16) => {
    for (const e of entries) {
      const u = e.leaf.align.renderCharToSrc[e.charIdx];
      if (u >= srcU16) return e.pmPos;
    }
    return entries.length ? entries[entries.length - 1].pmPos : null;
  };

  // Source u16 range → pieces (leaf + char window) for overlays.
  const piecesForRange = (sU16, eU16) => {
    const pieces = [];
    for (const sub of aSubs) {
      const leaf = sub.leaf;
      if (leaf.srcEnd <= sU16 || leaf.srcStart >= eU16) continue;
      const map = leaf.align.renderCharToSrc;
      const start = leaf.srcStart >= sU16 ? sub.startChar : charIndexForSrc(map, sU16);
      const end = leaf.srcEnd <= eU16 ? sub.startChar + sub.charCount : charIndexForSrc(map, eU16);
      const s = Math.max(start, sub.startChar);
      const e2 = Math.min(end, sub.startChar + sub.charCount);
      if (e2 > s) pieces.push({ leaf, startChar: s, endChar: e2 });
    }
    return pieces;
  };

  return { problems, entries, posToSrcU16, pmPosForSrcU16, piecesForRange };
}

function charIndexForSrc(map, srcU16) {
  let lo = 0;
  let hi = map.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (map[mid] <= srcU16) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}
