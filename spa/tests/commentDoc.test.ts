// The comment surface (TCK-0026): the PERMANENT selection-fidelity
// assertion (ADR 0001 §3.2 errata — the Milkdown lesson: selection↔text
// equality, cm-remark run.mjs test-3 style), multibyte/surrogate anchor
// mapping, the composer's POST body, overlay planning/application for the
// anchored/drifted/closed/removed states, the show-removed toggle, the
// open-count, and the CommentableDoc component over jsdom (selection →
// floating action → composer → POST; thread popover lifecycle ops).
//
// Ground truth for byte-equality with the Rust extraction is the e2e
// anchor-equivalence test (e2e/comments.spec.ts, built binary); these pin
// the JS-side invariants.

import { flushSync } from "svelte";
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import CommentableDoc from "../src/components/CommentableDoc.svelte";
import { renderDocument } from "../src/lib/markdown/render.ts";
import { RenderContext, parseAnchor } from "../src/lib/markdown/anchor.ts";
import {
  applyOverlays,
  buildCommentBody,
  commentThreads,
  commentTooltip,
  filterFlags,
  firstThread,
  openCommentCount,
  planOverlays,
  planSegments,
  threadOrder,
  u16ForChars,
  visibleComments,
} from "../src/lib/commentDoc.ts";
import type { CommentView } from "../src/api/types.ts";
import { jsonResponse, mountInto, navigate, ok } from "./helpers.ts";

// --- the fixture (the tricky-cases set; one spelling, reused everywhere) ----------------

const FIXTURE = [
  "# Commentable fixture — TCK-0026",
  "",
  "The cat jumps on the table. Second sentence for spans.",
  "",
  "Escapes \\*stay literal\\* and entity &amp; decodes.",
  "",
  "| status | note |",
  "| --- | --- |",
  "| todo | first |",
  "| doing | second |",
  "",
  "CJK run: 你好世界 — surrogate pair: 😀 ZWJ family: 👨‍👩‍👧 flag: 🇸🇪 combining: café tail.",
  "",
  "```rust",
  "// emoji inside a rust comment: 🎉",
  "let flag = '🇸🇪';",
  "```",
  "",
  "> a blockquote with `inline code` and **bold**",
  "",
  "1. ordered item",
  "2. second item",
  "",
  "Trailing paragraph after everything else.",
].join("\n");

function buildContext(): { ctx: RenderContext; host: HTMLElement } {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const result = renderDocument(FIXTURE, document);
  host.appendChild(result.root);
  return { ctx: new RenderContext(result.doc, result.leaves), host };
}

/** A DOM selection over [s, e) in CHARS of one leaf's rendered text. */
function selectChars(ctx: RenderContext, leaf: { node: Text }, s: number, e: number) {
  const range = document.createRange();
  range.setStart(leaf.node, u16ForChars(leaf.node.data, s));
  range.setEnd(leaf.node, u16ForChars(leaf.node.data, e));
  return ctx.selectionToAnchor(range);
}

/** Char (code-point) indexOf over a leaf's rendered text. */
function charIndexOf(haystack: string[], needle: string[]): number {
  outer: for (let i = 0; i + needle.length <= haystack.length; i++) {
    for (let j = 0; j < needle.length; j++) {
      if (haystack[i + j] !== needle[j]) continue outer;
    }
    return i;
  }
  return -1;
}

const points = (text: string): string[] => [...text];

// --- selection fidelity (PERMANENT — the ADR errata lesson) -------------------------------

describe("selection fidelity: every leaf maps selections to spans that extract the selected text", () => {
  const { ctx } = buildContext();

  it("prefix, suffix, and interior selections extract exactly the selected text (verbatim leaves)", () => {
    let verbatimChecked = 0;
    for (const leaf of ctx.leaves) {
      const n = points(leaf.node.data).length;
      if (n < 4) continue;
      const cases: Array<[number, number]> = [
        [0, Math.min(n, 5)],
        [Math.max(0, n - 5), n],
        [1, n - 1],
      ];
      for (const [s, e] of cases) {
        const got = selectChars(ctx, leaf, s, e);
        const from = parseAnchor(got.from);
        const to = parseAnchor(got.to);
        expect(
          from.line < to.line || (from.line === to.line && from.char <= to.char),
          `${got.from}→${got.to} must be ordered`,
        ).toBe(true);
        expect(got.src_text.length, `${got.from}→${got.to} must extract non-empty`).toBeGreaterThan(0);
        if (leaf.align.verbatim) {
          expect(
            got.src_text,
            `verbatim leaf selection must extract the selected text (${got.from}→${got.to})`,
          ).toBe(points(leaf.node.data).slice(s, e).join(""));
          verbatimChecked += 1;
        }
      }
    }
    expect(verbatimChecked).toBeGreaterThan(30); // the fixture has many verbatim leaves
  });

  it("a selection ending at a text-node END keeps the final char (the Milkdown errata)", () => {
    let checked = 0;
    for (const leaf of ctx.leaves) {
      const chars = points(leaf.node.data);
      if (!leaf.align.verbatim || chars.length < 6) continue;
      const got = selectChars(ctx, leaf, chars.length - 3, chars.length);
      expect(points(got.src_text).slice(-3).join(""), `end-of-node selection at ${got.to}`).toBe(
        chars.slice(-3).join(""),
      );
      checked += 1;
    }
    expect(checked).toBeGreaterThan(10);
  });

  it("a full-line leaf selected to its end produces the one-past-the-end cursor", () => {
    const leaf = ctx.leaves.find((l) => l.node.data.startsWith("Trailing paragraph"))!;
    expect(leaf).toBeDefined();
    const got = selectChars(ctx, leaf, 0, points(leaf.node.data).length);
    // The rendered line is the whole source line: to is the end-of-line cursor.
    expect(got.to).toBe(`L24-C${points(leaf.node.data).length + 1}`);
    expect(got.src_text).toBe(leaf.node.data);
  });
});

describe("image alt text is unanchorable (TCK-d8az)", () => {
  const doc = "see ![a crab](crab.png) here";
  const build = () => {
    const host = document.createElement("div");
    document.body.appendChild(host);
    const result = renderDocument(doc, document);
    host.appendChild(result.root);
    return { ctx: new RenderContext(result.doc, result.leaves), img: host.querySelector("img") as HTMLImageElement };
  };

  it("a selection on the image snaps to the neighbouring leaves, never into the alt text", () => {
    const { ctx, img } = build();
    expect(ctx.leaves.some((leaf) => leaf.node.data.includes("crab"))).toBe(false);
    const range = document.createRange();
    range.setStartBefore(img);
    range.setEndAfter(img);
    const got = ctx.selectionToAnchor(range);
    // The alt text "a crab" spans L1-C7..L1-C13; both boundaries land on a
    // leaf edge outside it (C5 past "see ", C24 before " here").
    for (const cursor of [got.from, got.to]) expect(["L1-C5", "L1-C24"]).toContain(cursor);
  });

  it("a stored anchor inside the alt text produces no highlight pieces", () => {
    const { ctx } = build();
    // "crab" inside the alt: chars 9..13 of the line → L1-C10..L1-C14.
    expect(ctx.anchorToPieces("L1-C10", "L1-C14").pieces).toEqual([]);
  });
});

describe("selection mapping: multibyte and surrogate semantics", () => {
  const { ctx } = buildContext();

  it("an astral emoji is ONE char (a UTF-16 miscount would shift the cursor by 2)", () => {
    const leaf = ctx.leaves.find((l) => l.node.data.includes("😀"))!;
    expect(leaf).toBeDefined();
    const chars = points(leaf.node.data);
    const start = charIndexOf(chars, [...": 😀 Z"]);
    const got = selectChars(ctx, leaf, start + 2, start + 3); // just the emoji
    expect(got.src_text).toBe("😀");
    const from = parseAnchor(got.from);
    const to = parseAnchor(got.to);
    expect(to.char - from.char).toBe(1);
    expect(from.line).toBe(to.line);
  });

  it("a ZWJ family selection counts 5 chars (👨 ZWJ 👩 ZWJ 👧)", () => {
    const leaf = ctx.leaves.find((l) => l.node.data.includes("\u200d"))!;
    expect(leaf).toBeDefined();
    const chars = points(leaf.node.data);
    const start = charIndexOf(chars, [..."👨‍👩‍👧"]);
    const got = selectChars(ctx, leaf, start, start + 5);
    expect(points(got.src_text)).toHaveLength(5);
    expect(got.src_text.startsWith("👨\u200d👩\u200d👧")).toBe(true);
  });

  it("combining marks and CJK runs count as separate chars on both sides", () => {
    const leaf = ctx.leaves.find((l) => l.node.data.includes("café"))!;
    expect(leaf).toBeDefined();
    const chars = points(leaf.node.data);
    const cafe = charIndexOf(chars, [..."café"]); // c a f e U+0301 = 5 chars
    const got = selectChars(ctx, leaf, cafe, cafe + 5);
    expect(got.src_text).toBe("café");
    const cjk = charIndexOf(chars, [..."你好世界"]);
    const gotCjk = selectChars(ctx, leaf, cjk, cjk + 4);
    expect(gotCjk.src_text).toBe("你好世界");
  });

  it("a selection inside a code fence maps to the chars between the fences", () => {
    const leaf = ctx.leaves.find((l) => l.node.data.includes("emoji inside a rust comment"))!;
    expect(leaf).toBeDefined();
    const chars = points(leaf.node.data);
    const start = charIndexOf(chars, [..."🎉"]);
    const got = selectChars(ctx, leaf, start - 2, start + 1); // ": 🎉"
    expect(got.src_text).toBe(": 🎉");
    expect(got.from).toBe("L15-C31"); // the ":" — "// emoji inside a rust comment" is 30 chars
    expect(got.to).toBe("L15-C34"); // one past the 1-char emoji
  });
});

// --- selection fidelity: entities (F1 regression — the permanent test extended) ----------
//
// `alignLeaf` used to check plain equality BEFORE the entity branch, so an
// entity decoding to its own first char (`&amp;`/`&#38;` -> `&`) consumed
// the bare `&` and drifted every later boundary into entity bytes. These
// pin the walk through entities on DECODED leaves (and verbatim code).

const ENTITY_DOC = [
  "# entity fixture — F1",
  "",
  "Alpha &amp; omega &lt; gamma &copy; team &#38; final",
  "",
  "| left | right |",
  "| --- | --- |",
  "| cell &amp; tail | hex &#x3c; end |",
  "",
  "Plain tail after the table.",
].join("\n");

/** Test-side entity decoder (the engine's NAMED_ENTITIES semantics). */
function decodeEntities(text: string): string {
  const named: Record<string, string> = {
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
  return text.replace(/&(amp|lt|gt|quot|apos|copy|nbsp|hellip|mdash|ndash|check|#x[0-9a-fA-F]+|#X[0-9a-fA-F]+|#\d+);/g, (_m, body: string) => {
    if (body.startsWith("#x") || body.startsWith("#X")) return String.fromCodePoint(parseInt(body.slice(2), 16));
    if (body.startsWith("#")) return String.fromCodePoint(parseInt(body.slice(1), 10));
    return named[body] as string;
  });
}

describe("selection fidelity: entity leaves map selections to spans that extract the source form", () => {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const result = renderDocument(ENTITY_DOC, document);
  host.appendChild(result.root);
  const ctx = new RenderContext(result.doc, result.leaves);

  afterAll(() => {
    host.remove();
  });

  it("pinned spans through every entity class (named, alias-decoded, numeric, hex)", () => {
    // Source line 3 (52 chars): `Alpha &amp; omega &lt; gamma &copy; team &#38; final`
    // Rendered (36 chars):        `Alpha & omega < gamma © team & final`
    const leaf = ctx.leaves.find((l) => l.node.data.includes("omega"))!;
    expect(leaf).toBeDefined();
    expect(leaf.node.data).toBe("Alpha & omega < gamma © team & final");
    expect(leaf.align.verbatim).toBe(false);
    const cases: Array<[number, number, string, string, string]> = [
      // [rendered s, e) -> from, to, src_text (the SOURCE form)
      [6, 7, "L3-C7", "L3-C12", "&amp;"], // just the rendered & (named)
      [14, 15, "L3-C19", "L3-C23", "&lt;"], // the rendered <
      [22, 23, "L3-C30", "L3-C36", "&copy;"], // the rendered ©
      [29, 30, "L3-C42", "L3-C47", "&#38;"], // the rendered & (numeric)
      [8, 13, "L3-C13", "L3-C18", "omega"], // BETWEEN entities (drift killer)
      [16, 21, "L3-C24", "L3-C29", "gamma"],
      [31, 36, "L3-C48", "L3-C53", "final"], // after ALL entities
      [0, 7, "L3-C1", "L3-C12", "Alpha &amp;"], // boundary lands AFTER the entity
      [6, 13, "L3-C7", "L3-C18", "&amp; omega"], // spanning a named entity
      [24, 36, "L3-C37", "L3-C53", "team &#38; final"], // spanning a numeric ref
      [0, 36, "L3-C1", "L3-C53", "Alpha &amp; omega &lt; gamma &copy; team &#38; final"],
    ];
    for (const [s, e, from, to, srcText] of cases) {
      const got = selectChars(ctx, leaf, s, e);
      expect(got.from, `[${s},${e}) from`).toBe(from);
      expect(got.to, `[${s},${e}) to`).toBe(to);
      expect(got.src_text, `[${s},${e}) src_text`).toBe(srcText);
    }
  });

  it("every [s,e) window over every entity leaf extracts text that decodes to the selection", () => {
    let checked = 0;
    for (const leaf of ctx.leaves) {
      const chars = points(leaf.node.data);
      if (chars.length < 2) continue;
      for (let s = 0; s < chars.length; s++) {
        for (let e = s + 1; e <= chars.length; e++) {
          const got = selectChars(ctx, leaf, s, e);
          // The selection↔text equality, generalized to entity leaves:
          // the extracted SOURCE form must decode back to exactly the
          // selected rendered text.
          expect(
            decodeEntities(got.src_text),
            `${got.from}→${got.to} must decode to the selection`,
          ).toBe(chars.slice(s, e).join(""));
          checked += 1;
        }
      }
    }
    expect(checked).toBeGreaterThan(700); // the paragraph + both table cells, all windows
  });

  it("a raw entity inside a CODE leaf stays verbatim (plain 1:1 mapping)", () => {
    const doc = "```text\na &amp; b &copy; c\n```\n";
    const local = renderDocument(doc, document);
    const localCtx = new RenderContext(local.doc, local.leaves);
    const leaf = local.leaves.find((l) => l.node.data.includes("&amp;"))!;
    expect(leaf).toBeDefined();
    expect(leaf.align.verbatim).toBe(true); // nothing decoded in code
    expect(leaf.node.data).toContain("&amp; b &copy; c");
    const chars = points(leaf.node.data);
    const start = charIndexOf(chars, [..."&amp;"]);
    const got = selectChars(localCtx, leaf, start, start + 5);
    expect(got.src_text).toBe("&amp;"); // the RAW entity text, byte-for-byte
    const mid = charIndexOf(chars, [..."b &copy; c"]);
    const gotTail = selectChars(localCtx, leaf, mid, chars.length);
    expect(gotTail.src_text).toBe("b &copy; c");
  });
});


describe("buildCommentBody", () => {
  it("is exactly the CLI `comment add` flag set", () => {
    expect(
      buildCommentBody("desc", { from: "L3-C1", to: "L6-C270", src_text: "quoted" }, "body **md**"),
    ).toEqual({
      target: "desc",
      from: "L3-C1",
      to: "L6-C270",
      src_text: "quoted",
      text: "body **md**",
    });
  });
});

// --- overlay planning/application ----------------------------------------------------------

function comment(overrides: Partial<CommentView> = {}): CommentView {
  return {
    id: "c-000001",
    date: "2026-08-24T18:00:00Z",
    target: "desc",
    target_revision: "aaaa1111aaaa1111",
    from: "L3-C1",
    to: "L3-C5",
    src_text: "The ",
    text: "a comment",
    status: "open",
    drifted: false,
    ...overrides,
  };
}

describe("planOverlays / planSegments / applyOverlays", () => {
  const { ctx, host } = buildContext();

  it("plans anchored comments as span pieces and drifted ones as marker-only", () => {
    const items = planOverlays(ctx, [
      comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat" }),
      comment({ id: "c-2", drifted: true, from: "L3-C99", to: "L3-C99" }),
    ]);
    expect(items[0]?.kind).toBe("anchored");
    expect(items[0]?.pieces.length).toBeGreaterThan(0);
    expect(items[1]?.kind).toBe("drifted");
    expect(items[1]?.pieces).toEqual([]);
  });

  it("degrades a corrupt stored anchor to the drifted rendering (never hidden)", () => {
    const items = planOverlays(ctx, [comment({ id: "c-3", from: "garbage", to: "x" })]);
    expect(items[0]?.kind).toBe("drifted");
  });

  it("segments overlapping comments into nested marks (one splitText pass)", () => {
    const cat = comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat" });
    const jumps = comment({ id: "c-2", from: "L3-C9", to: "L3-C14", src_text: "jumps" });
    const both = comment({ id: "c-3", from: "L3-C5", to: "L3-C14", src_text: "cat jumps" });
    const segments = planSegments(planOverlays(ctx, [cat, jumps, both]));
    // The "cat" segment is covered by c-1 and c-3; "jumps" by c-2 and c-3.
    const catSeg = segments.find((s) => points(s.leaf.node.data).slice(s.rStart, s.rEnd).join("") === "cat");
    const jumpSeg = segments.find(
      (s) => points(s.leaf.node.data).slice(s.rStart, s.rEnd).join("") === "jumps",
    );
    expect(catSeg?.items.map((i) => i.comment.id).sort()).toEqual(["c-1", "c-3"]);
    expect(jumpSeg?.items.map((i) => i.comment.id).sort()).toEqual(["c-2", "c-3"]);
  });

  it("applies highlight marks + marker chips, and drift markers WITHOUT spans", () => {
    const local = buildContext();
    applyOverlays(local.ctx, document, [
      comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat", text: "about the cat" }),
      comment({ id: "c-2", from: "L3-C5", to: "L3-C8", src_text: "cat", status: "closed" }),
      comment({ id: "c-3", drifted: true, from: "L3-C40", to: "L3-C44", text: "gone" }),
    ]);
    const marks1 = local.host.querySelectorAll('mark.cmt-mark[data-comment-id="c-1"]');
    expect(marks1.length).toBeGreaterThanOrEqual(1);
    expect(marks1[0]?.textContent).toContain("cat");
    const closed = local.host.querySelector('mark.cmt-mark[data-comment-id="c-2"]');
    expect(closed?.classList.contains("closed")).toBe(true);
    // Drifted: a marker exists, no highlight span.
    expect(local.host.querySelector('mark.cmt-mark[data-comment-id="c-3"]')).toBeNull();
    const marker = local.host.querySelector('[data-testid="comment-marker"][data-comment-id="c-3"]');
    expect(marker?.getAttribute("data-drifted")).toBe("true");
    // Marker chips on anchored comments too (first segment in document order).
    expect(local.host.querySelector('[data-testid="comment-marker"][data-comment-id="c-1"]')).not.toBeNull();
  });

  it("selections still map exactly AFTER overlays split the text nodes (the composition regression)", () => {
    const local = buildContext();
    // A full-sentence mark (L3-C1→L3-C28 = "The cat jumps on the table.").
    const after = applyOverlays(local.ctx, document, [
      comment({ id: "c-1", from: "L3-C1", to: "L3-C28", src_text: "The cat jumps on the table." }),
    ]);
    const mark = local.host.querySelector('mark[data-comment-id="c-1"]') as HTMLElement;
    expect(mark).not.toBeNull();
    const textNode = mark.firstChild as Text; // the wrapped text (marker rides after)
    expect(textNode.data).toBe("The cat jumps on the table.");
    const range = document.createRange();
    range.setStart(textNode, 8); // u16 — "jumps" starts at char 8
    range.setEnd(textNode, 13);
    const got = after.selectionToAnchor(range);
    expect(got.src_text).toBe("jumps");
    expect(got.from).toBe("L3-C9");
    expect(got.to).toBe("L3-C14");
  });
});

// --- word snapping for NEW selections (TCK-0099) ---------------------------------------------

describe("selectionToAnchor snapWords: new selections snap to word boundaries (TCK-0099)", () => {
  /** Render `md`, select the rendered chars [s, e) of the leaf containing
   * `needle` (offsets relative to the needle), and map with/without snap. */
  function snapSelect(md: string, needle: string, s: number, e: number, snapWords = true) {
    const host = document.createElement("div");
    document.body.appendChild(host);
    const result = renderDocument(md, document);
    host.appendChild(result.root);
    const ctx = new RenderContext(result.doc, result.leaves);
    const leaf = result.leaves.find((row) => row.node.data.includes(needle));
    if (!leaf) throw new Error(`no leaf with ${needle}`);
    const at = leaf.node.data.indexOf(needle);
    const range = document.createRange();
    range.setStart(leaf.node, at + s);
    range.setEnd(leaf.node, at + e);
    const span = ctx.selectionToAnchor(range, { snapWords });
    host.remove();
    return span;
  }

  it("a selection inside a word widens to the whole word ('not' in 'notes' anchors 'notes')", () => {
    const md = "These notes describe the flow.\n";
    expect(snapSelect(md, "notes", 0, 3)).toEqual({ from: "L1-C7", to: "L1-C12", src_text: "notes" });
    expect(snapSelect(md, "notes", 2, 4).src_text).toBe("notes");
    // Without the option the mapping is the raw selection (stored rows,
    // the ADR fidelity harness) — unchanged.
    expect(snapSelect(md, "notes", 0, 3, false).src_text).toBe("not");
  });

  it("both ends snap outward across a multi-word drag; edge whitespace trims", () => {
    const md = "The cat jumps on the table.\n";
    expect(snapSelect(md, "cat jumps", 1, 7).src_text).toBe("cat jumps");
    expect(snapSelect(md, " jumps ", 0, 7).src_text).toBe("jumps");
    // An all-whitespace drag collapses to empty (the action never shows).
    expect(snapSelect(md, " jumps", 0, 1).src_text).toBe("");
  });

  it("never runs into markup: emphasis delimiters, code ticks, link syntax, entities", () => {
    expect(snapSelect("Some **bold** text.\n", "bold", 1, 3).src_text).toBe("bold");
    expect(snapSelect("Use `open` here.\n", "open", 1, 2).src_text).toBe("open");
    expect(snapSelect("See [the docs](https://x.test/page) now.\n", "docs", 0, 2).src_text).toBe("docs");
    const entity = snapSelect("Tom &amp; Jerry run.\n", "Jerry", 0, 2);
    expect(entity.src_text).toBe("Jerry");
  });

  it("an apostrophe between letters joins the word; multibyte words snap by chars", () => {
    expect(snapSelect("We don't stop.\n", "don't", 0, 2).src_text).toBe("don't");
    expect(snapSelect("Le café ouvre.\n", "café", 1, 2)).toEqual({ from: "L1-C4", to: "L1-C8", src_text: "café" });
    expect(snapSelect("CJK: 你好世界 end.\n", "你好世界", 1, 2).src_text).toBe("你好世界");
  });

  it("snapped spans round-trip: the anchor's own extraction IS the snapped text", () => {
    const { ctx } = buildContext();
    const leaf = ctx.leaves.find((row) => row.node.data.includes("Second sentence"))!;
    const at = leaf.node.data.indexOf("Second sentence");
    const range = document.createRange();
    range.setStart(leaf.node, at + 2);
    range.setEnd(leaf.node, at + 9);
    const span = ctx.selectionToAnchor(range, { snapWords: true });
    expect(span.src_text).toBe("Second sentence");
    const pieces = ctx.anchorToPieces(span.from, span.to).pieces;
    expect(pieces.map((p) => p.leaf.align.rChars.slice(p.rStart, p.rEnd).join("")).join("")).toBe("Second sentence");
  });
});

// --- the filter, tooltip and thread list (TCK-0099) -------------------------------------------

describe("the comments filter, marker tooltip and thread list (TCK-0099)", () => {
  it("filterFlags: open → + resolved → + removed, cumulative", () => {
    expect(filterFlags("open")).toEqual({ showResolved: false, showRemoved: false });
    expect(filterFlags("resolved")).toEqual({ showResolved: true, showRemoved: false });
    expect(filterFlags("all")).toEqual({ showResolved: true, showRemoved: true });
  });

  it("visibleComments hides resolved rows unless the resolved level shows them", () => {
    const open = comment({ id: "c-1", status: "open" });
    const closed = comment({ id: "c-2", status: "closed" });
    const gone = comment({ id: "c-3", status: "closed", deleted_at: "2026-08-24T19:00:00Z" });
    expect(visibleComments([open, closed], [gone], false, false).map((r) => r.id)).toEqual(["c-1"]);
    expect(visibleComments([open, closed], [gone], false, true).map((r) => r.id)).toEqual(["c-1", "c-2"]);
    expect(visibleComments([open, closed], [gone], true, true).map((r) => r.id)).toEqual(["c-1", "c-2", "c-3"]);
  });

  it("commentTooltip reads the first non-blank line, capped, with the state suffix — never coordinates", () => {
    expect(commentTooltip(comment({ text: "\n  First line here  \nsecond" }))).toBe("First line here");
    expect(commentTooltip(comment({ text: "x".repeat(100) }))).toBe(`${"x".repeat(79)}…`);
    expect(commentTooltip(comment({ text: "done", status: "closed" }))).toBe("done (resolved)");
    expect(commentTooltip(comment({ text: "lost", drifted: true }))).toBe("lost (drifted)");
    expect(commentTooltip(comment({ text: "   " }))).toBe("Comment");
    expect(commentTooltip(comment({ text: "hi" }))).not.toMatch(/L\d+-C\d+/);
  });

  it("commentThreads lists description, spec, report, each document in anchor order", () => {
    const rows = [
      comment({ id: "r-1", target: "report", from: "L1-C1" }),
      comment({ id: "s-1", target: "spec", from: "L1-C1" }),
      comment({ id: "d-2", target: "desc", from: "L5-C1", status: "closed" }),
      comment({ id: "d-1", target: "desc", from: "L2-C4" }),
      comment({ id: "d-bad", target: "desc", from: "garbage" }),
    ];
    expect(commentThreads(rows).map((r) => r.id)).toEqual(["d-1", "d-2", "d-bad", "s-1", "r-1"]);
  });
});

// --- the toggle and the count ---------------------------------------------------------------

describe("visibleComments / openCommentCount", () => {
  const open = comment({ id: "c-1", status: "open" });
  const closed = comment({ id: "c-2", status: "closed" });
  const gone = comment({ id: "c-3", deleted_at: "2026-08-24T19:00:00Z" });

  it("hides tombstones unless the toggle is on; never duplicates a live row", () => {
    expect(visibleComments([open, closed], [gone], false).map((r) => r.id)).toEqual(["c-1", "c-2"]);
    expect(visibleComments([open, closed], [gone], true).map((r) => r.id)).toEqual(["c-1", "c-2", "c-3"]);
    const resurrected = comment({ id: "c-3" });
    expect(visibleComments([open, resurrected], [gone], true).map((r) => r.id)).toEqual(["c-1", "c-3"]);
  });

  it("counts open, not removed (the store's ticket_counts rule)", () => {
    expect(openCommentCount([open, closed, gone])).toBe(1);
    expect(openCommentCount([])).toBe(0);
  });
});

// --- the reading-view presence helpers (TCK-0061) --------------------------------------------

describe("threadOrder / firstThread", () => {
  it("orders open rows in document order — line first, then char on a line", () => {
    const rows = [
      comment({ id: "c-l5", from: "L5-C1", to: "L5-C9" }),
      comment({ id: "c-l3b", from: "L3-C9", to: "L3-C14" }),
      comment({ id: "c-l3a", from: "L3-C5", to: "L3-C8" }),
    ];
    expect(threadOrder(rows).map((row) => row.id)).toEqual(["c-l3a", "c-l3b", "c-l5"]);
    expect(firstThread(rows)).toBe("c-l3a");
  });

  it("counts open only: closed and removed excluded, drifted open rows kept", () => {
    const rows = [
      comment({ id: "c-open", from: "L3-C5", to: "L3-C8" }),
      comment({ id: "c-closed", from: "L3-C6", to: "L3-C8", status: "closed" }),
      comment({ id: "c-gone", from: "L3-C7", to: "L3-C8", deleted_at: "2026-08-24T19:00:00Z" }),
      comment({ id: "c-drift", from: "L3-C99", to: "L3-C99", drifted: true }),
    ];
    // The drifted open row counts AND sorts by its stored (stale) anchor.
    expect(threadOrder(rows).map((row) => row.id)).toEqual(["c-open", "c-drift"]);
    expect(firstThread(rows)).toBe("c-open");
    expect(firstThread([comment({ id: "c-x", status: "closed" })])).toBeUndefined();
    expect(firstThread([])).toBeUndefined();
  });

  it("an unparseable stored anchor sorts last instead of throwing", () => {
    const rows = [comment({ id: "c-bad", from: "garbage", to: "x" }), comment({ id: "c-ok", from: "L3-C5" })];
    expect(threadOrder(rows).map((row) => row.id)).toEqual(["c-ok", "c-bad"]);
    expect(firstThread(rows)).toBe("c-ok");
  });
});

// --- the component (jsdom) -------------------------------------------------------------------

describe("CommentableDoc component", () => {
  let fetchMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    navigate("/TST/t/TST-0001"); // API paths name the route's project
    fetchMock = vi.fn();
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  function rows(...items: CommentView[]): CommentView[] {
    return items;
  }

  it("renders overlays for its target only and opens a thread on mark click", async () => {
    const { target, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(
        comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat", text: "about the cat" }),
        comment({ id: "c-2", target: "spec", from: "L3-C5", to: "L3-C8" }),
      ),
    });
    expect(target.querySelector('mark[data-comment-id="c-1"]')).not.toBeNull();
    expect(target.querySelector('mark[data-comment-id="c-2"]')).toBeNull(); // spec row, desc pane
    (target.querySelector('mark[data-comment-id="c-1"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="comment-thread"]')).not.toBeNull();
    });
    const thread = target.querySelector('[data-testid="comment-thread"]') as HTMLElement;
    expect(thread.getAttribute("data-comment-id")).toBe("c-1");
    expect(thread.querySelector('[data-testid="thread-status"]')?.textContent).toBe("open");
    expect(thread.querySelector('[data-testid="thread-src"]')?.textContent).toBe("cat");
    expect(thread.querySelector('[data-testid="thread-drifted"]')).toBeNull();
    destroy();
  });

  it("the thread header reads '3d ago' recently and a bare date past a week (TCK-0096)", async () => {
    const day = 24 * 60 * 60_000;
    const recent = new Date(Date.now() - 3 * day - 60_000).toISOString();
    const { target, instance, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(
        comment({ id: "c-old", date: "2026-08-27T10:00:00Z", from: "L3-C5", to: "L3-C8" }),
        comment({ id: "c-new", date: recent, from: "L3-C5", to: "L3-C8" }),
      ),
    });
    const meta = async (id: string): Promise<string> => {
      instance.openThreadFor(id);
      let text = "";
      await vi.waitFor(() => {
        const thread = target.querySelector(`[data-testid="comment-thread"][data-comment-id="${id}"]`);
        expect(thread).not.toBeNull();
        text = thread!.querySelector('[data-testid="thread-meta"]')!.textContent!.replace(/\s+/g, " ").trim();
      });
      return text;
    };
    expect(await meta("c-old")).toBe("2026-08-27 · description");
    (target.querySelector('[data-testid="thread-dismiss"]') as HTMLElement).click();
    expect(await meta("c-new")).toBe("3d ago · description");
    destroy();
  });

  it("an HTML comment is not shown; a comment on it keeps a marker (TCK-e97g)", () => {
    const { target, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: "## Why\n\n<!-- say why -->\n\nText.\n",
      comments: rows(comment({ id: "c-1", from: "L3-C6", to: "L3-C8", src_text: "say" })),
    });
    expect(target.querySelector(".md-hidden")?.textContent).toBe("<!-- say why -->");
    expect(target.querySelector(".raw-html")).toBeNull();
    const markers = [...target.querySelectorAll('[data-testid="comment-marker"]')];
    expect(markers).toHaveLength(1);
    expect(markers[0]!.closest(".md-hidden")).toBeNull();
    destroy();
  });

  it("a drifted comment renders its marker and the (drifted) chip — never hidden", async () => {
    const { target, instance, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(comment({ id: "c-9", drifted: true, from: "L3-C40", to: "L3-C44" })),
    });
    expect(target.querySelector("mark.cmt-mark")).toBeNull();
    const marker = target.querySelector('[data-testid="comment-marker"][data-comment-id="c-9"]') as HTMLElement;
    expect(marker).not.toBeNull();
    marker.click();
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="thread-drifted"]')).not.toBeNull();
    });
    // The chip's jump path works through the drifted `sup` too — and a
    // drifted host never bands (ADR 0001 §4: notice/marker only).
    const host = target.querySelector(".cdoc-host") as HTMLElement;
    expect(host.querySelector(".cmt-band")).toBeNull();
    (target.querySelector('[data-testid="thread-dismiss"]') as HTMLElement).click();
    instance.openThreadFor("c-9");
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="comment-thread"]')).not.toBeNull();
    });
    destroy();
  });

  it("bands the paragraph hosting anchored comments — one band per block; drifted/removed/locked never band (TCK-0061)", () => {
    const two = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(
        comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat" }),
        comment({ id: "c-2", from: "L3-C9", to: "L3-C14", src_text: "jumps" }),
      ),
    });
    const host = two.target.querySelector(".cdoc-host") as HTMLElement;
    // Two comments, ONE paragraph → exactly one banded block (deduped).
    expect(host.querySelectorAll("p.cmt-band")).toHaveLength(1);
    // (textContent carries the 💬 marker chips — strip them for the check.)
    expect(host.querySelector("p.cmt-band")?.textContent?.replaceAll("💬", "")).toContain(
      "The cat jumps on the table.",
    );
    // Other blocks (headings, the trailing paragraph) stay unbanded.
    expect(host.querySelectorAll(".cmt-band")).toHaveLength(1);
    two.destroy();

    const removed = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: [],
      tombstones: rows(comment({ id: "c-8", deleted_at: "2026-08-24T19:00:00Z" })),
      showRemoved: true, // the struck rendering is visible — still no band
    });
    expect(removed.target.querySelector("mark.cmt-mark.removed")).not.toBeNull();
    expect(removed.target.querySelector(".cmt-band")).toBeNull();
    removed.destroy();

    const locked = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(comment({ id: "c-1", from: "L3-C5", to: "L3-C8" })),
      locked: true,
    });
    expect(locked.target.querySelector(".cmt-band")).toBeNull();
    locked.destroy();
  });

  it("openThreadFor opens the named thread's popover and lifts its band (TCK-0061)", async () => {
    const { target, instance, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(
        comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat", text: "about the cat" }),
        comment({ id: "c-2", from: "L3-C9", to: "L3-C14", src_text: "jumps", text: "about jumps" }),
      ),
    });
    const host = target.querySelector(".cdoc-host") as HTMLElement;
    instance.openThreadFor("c-2");
    await vi.waitFor(() => {
      const thread = target.querySelector('[data-testid="comment-thread"]');
      expect(thread?.getAttribute("data-comment-id")).toBe("c-2");
    });
    // The emphasis classes ride the same open: the shared paragraph's band
    // lifts once; only the opened thread's marks carry cmt-active.
    expect(host.querySelector("p.cmt-band.cmt-band-active")).not.toBeNull();
    expect(host.querySelectorAll(".cmt-band-active")).toHaveLength(1);
    expect(host.querySelector('mark.cmt-mark.cmt-active[data-comment-id="c-2"]')).not.toBeNull();
    expect(host.querySelector('mark.cmt-mark.cmt-active[data-comment-id="c-1"]')).toBeNull();
    destroy();
  });

  it("selection → floating action → composer → POST body equals the anchor triple", async () => {
    const { target, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: [],
    });
    // Script a DOM selection over "jumps" in the rendered paragraph.
    const host = target.querySelector(".cdoc-host") as HTMLElement;
    const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
    let node: Node | null = null;
    while ((node = walker.nextNode())) {
      if ((node as Text).data.includes("The cat jumps on the table.")) break;
    }
    expect(node).not.toBeNull();
    const text = (node as Text).data;
    const start = text.indexOf("jumps");
    const range = document.createRange();
    range.setStart(node as Text, start);
    range.setEnd(node as Text, start + "jumps".length);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    document.dispatchEvent(new Event("selectionchange"));
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="comment-action"]')).not.toBeNull();
    });
    (target.querySelector('[data-testid="comment-action"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="comment-composer"]')).not.toBeNull();
    });
    const composer = target.querySelector('[data-testid="comment-composer"]') as HTMLElement;
    expect(composer.querySelector('[data-testid="comment-composer-quote"]')?.textContent).toContain("jumps");
    // TCK-0099: the range is the quote's tooltip/data-range, never visible copy.
    expect(composer.querySelector('[data-testid="comment-composer-range"]')).toBeNull();
    expect(composer.querySelector('[data-testid="comment-composer-quote"]')?.getAttribute("data-range")).toBe("L3-C9→L3-C14");
    expect(composer.textContent).not.toMatch(/L\d+-C\d+/);

    fetchMock.mockResolvedValueOnce(ok(comment({ id: "c-7", from: "L3-C9", to: "L3-C14", src_text: "jumps" })));
    const input = composer.querySelector('[data-testid="comment-composer-text"]') as HTMLTextAreaElement;
    input.value = "why jumps?";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    // The Save button enables on the state flush AFTER the input event.
    await vi.waitFor(() => {
      const save = composer.querySelector('[data-testid="comment-composer-save"]') as HTMLButtonElement;
      expect(save.disabled).toBe(false);
    });
    (composer.querySelector('[data-testid="comment-composer-save"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(1);
    });
    const call = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(call[0]).toBe("/api/projects/TST/tasks/TST-0001/comments");
    expect(JSON.parse(String(call[1].body))).toEqual({
      target: "desc",
      from: "L3-C9",
      to: "L3-C14",
      src_text: "jumps",
      text: "why jumps?",
    });
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="comment-composer"]')).toBeNull(); // closed on success
    });
    destroy();
  });

  it("lifecycle ops post the CLI-equivalent bodies; remove keeps the tombstone callback", async () => {
    const removed: CommentView[] = [];
    const { target, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat" })),
      onRemoved: (row: CommentView) => removed.push(row),
    });
    (target.querySelector('mark[data-comment-id="c-1"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="thread-close"]')).not.toBeNull();
    });

    fetchMock.mockResolvedValueOnce(ok(comment({ id: "c-1", status: "closed" })));
    (target.querySelector('[data-testid="thread-close"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(1);
    });
    expect(fetchMock.mock.calls[0]?.[1]?.method).toBe("PATCH");
    expect(JSON.parse(String(fetchMock.mock.calls[0]?.[1]?.body))).toEqual({ status: "closed" });
    // The buttons re-enable only after the op's finally lands (busy clears).
    await vi.waitFor(() => {
      const editBtn = target.querySelector('[data-testid="thread-edit"]') as HTMLButtonElement;
      expect(editBtn.disabled).toBe(false);
    });

    // Edit flow: textarea → PATCH {text}.
    fetchMock.mockResolvedValueOnce(ok(comment({ id: "c-1", text: "edited" })));
    (target.querySelector('[data-testid="thread-edit"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="thread-edit-text"]')).not.toBeNull();
    });
    const edit = target.querySelector('[data-testid="thread-edit-text"]') as HTMLTextAreaElement;
    edit.value = "edited";
    edit.dispatchEvent(new Event("input", { bubbles: true }));
    await vi.waitFor(() => {
      const saveBtn = target.querySelector('[data-testid="thread-edit-save"]') as HTMLButtonElement;
      expect(saveBtn.disabled).toBe(false);
    });
    (target.querySelector('[data-testid="thread-edit-save"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(2);
    });
    expect(JSON.parse(String(fetchMock.mock.calls[1]?.[1]?.body))).toEqual({ text: "edited" });

    // Remove: DELETE + the tombstone callback (the only removed-row view).
    fetchMock.mockResolvedValueOnce(
      ok(comment({ id: "c-1", deleted_at: "2026-08-24T19:00:00Z" })),
    );
    await vi.waitFor(() => {
      const removeBtn = target.querySelector('[data-testid="thread-remove"]') as HTMLButtonElement;
      expect(removeBtn.disabled).toBe(false);
    });
    (target.querySelector('[data-testid="thread-remove"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(3);
    });
    expect(fetchMock.mock.calls[2]?.[1]?.method).toBe("DELETE");
    await vi.waitFor(() => {
      expect(removed.map((row) => row.id)).toEqual(["c-1"]);
    });
    destroy();
  });

  it("overlap: span clicks cycle the covering stack; a marker chip opens its exact thread (F2)", async () => {
    const { target, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(
        comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat", text: "outer comment" }),
        comment({ id: "c-2", from: "L3-C5", to: "L3-C8", src_text: "cat", text: "inner comment" }),
      ),
    });
    const inner = target.querySelector('mark[data-comment-id="c-2"]') as HTMLElement;
    expect(inner).not.toBeNull();

    const openId = (): string | null =>
      target.querySelector('[data-testid="comment-thread"]')?.getAttribute("data-comment-id") ?? null;

    // Fresh span click → the INNERMOST covering mark (unchanged rule).
    inner.click();
    await vi.waitFor(() => expect(openId()).toBe("c-2"));
    // Repeat clicks of the SAME overlap region cycle its stack.
    inner.click();
    await vi.waitFor(() => expect(openId()).toBe("c-1"));
    inner.click();
    await vi.waitFor(() => expect(openId()).toBe("c-2"));
    // A marker chip is the direct path — its exact id, no cycling.
    (target.querySelector('[data-testid="comment-marker"][data-comment-id="c-1"]') as HTMLElement).click();
    await vi.waitFor(() => expect(openId()).toBe("c-1"));
    destroy();
  });

  it("a near-bottom selection flips the composer above the selection, inside the viewport (F3)", async () => {
    vi.stubGlobal("innerHeight", 640);
    const realRect = Range.prototype.getBoundingClientRect;
    Range.prototype.getBoundingClientRect = () =>
      ({ left: 40, top: 600, bottom: 640, right: 200, width: 160, height: 40 }) as DOMRect;
    const topOf = (el: HTMLElement): number => {
      // The floating action keeps its hand-rolled inline `top`; the
      // composer (bits-ui Popover, TCK-0069) is positioned through its
      // floating WRAPPER's inline transform. Same question, same pixels.
      const own = /top:\s*(-?\d+(?:\.\d+)?)px/.exec(el.getAttribute("style") ?? "");
      if (own) return Number(own[1]);
      const wrapper = el.closest("[data-bits-floating-content-wrapper]");
      const match = /translate\(-?\d+(?:\.\d+)?px,\s*(-?\d+(?:\.\d+)?)px\)/.exec(
        wrapper?.getAttribute("style") ?? "",
      );
      return match ? Number(match[1]) : NaN;
    };
    try {
      const { target, destroy } = mountInto(CommentableDoc, {
        id: "TST-0001",
        target: "desc",
        content: "# T\n\nThe cat jumps on the table.\n",
        comments: [],
      });
      const node = [...target.querySelectorAll(".cdoc-host *")]
        .flatMap((el) => [...el.childNodes])
        .find((n) => n.nodeType === 3 && (n as Text).data.includes("jumps")) as Text | undefined;
      expect(node).toBeDefined();
      const start = node!.data.indexOf("jumps");
      const range = document.createRange();
      range.setStart(node!, start);
      range.setEnd(node!, start + 5);
      const selection = document.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
      document.dispatchEvent(new Event("selectionchange"));
      await vi.waitFor(() => {
        expect(target.querySelector('[data-testid="comment-action"]')).not.toBeNull();
      });
      // The action itself is y-clamped into the 640px viewport…
      const actionEl = target.querySelector('[data-testid="comment-action"]') as HTMLElement;
      expect(topOf(actionEl)).toBeLessThanOrEqual(640 - 32 - 8);
      actionEl.click();
      await vi.waitFor(() => {
        expect(target.querySelector('[data-testid="comment-composer"]')).not.toBeNull();
      });
      // …and the composer FLIPS above the selection instead of opening
      // below the fold: its top keeps the whole panel (360px estimate)
      // inside the viewport, above the selection's top (600).
      const composerEl = target.querySelector('[data-testid="comment-composer"]') as HTMLElement;
      const composerTop = topOf(composerEl);
      expect(composerTop).toBeGreaterThanOrEqual(8);
      expect(composerTop + 360).toBeLessThanOrEqual(640 - 8);
      expect(composerTop).toBeLessThan(600);
      destroy();
    } finally {
      Range.prototype.getBoundingClientRect = realRect;
    }
  });

  it("a mid-viewport selection keeps the composer below the selection (no flip needed)", async () => {
    vi.stubGlobal("innerHeight", 640);
    const realRect = Range.prototype.getBoundingClientRect;
    Range.prototype.getBoundingClientRect = () =>
      ({ left: 40, top: 100, bottom: 140, right: 200, width: 160, height: 40 }) as DOMRect;
    const topOf = (el: HTMLElement): number => {
      // TCK-0069: the composer's top lives on the bits-ui floating
      // wrapper's transform now (see the flip test above).
      const wrapper = el.closest("[data-bits-floating-content-wrapper]");
      const match = /translate\(-?\d+(?:\.\d+)?px,\s*(-?\d+(?:\.\d+)?)px\)/.exec(
        wrapper?.getAttribute("style") ?? "",
      );
      return match ? Number(match[1]) : NaN;
    };
    try {
      const { target, destroy } = mountInto(CommentableDoc, {
        id: "TST-0001",
        target: "desc",
        content: "# T\n\nThe cat jumps on the table.\n",
        comments: [],
      });
      const node = [...target.querySelectorAll(".cdoc-host *")]
        .flatMap((el) => [...el.childNodes])
        .find((n) => n.nodeType === 3 && (n as Text).data.includes("jumps")) as Text | undefined;
      expect(node).toBeDefined();
      const start = node!.data.indexOf("jumps");
      const range = document.createRange();
      range.setStart(node!, start);
      range.setEnd(node!, start + 5);
      const selection = document.getSelection();
      selection?.removeAllRanges();
      selection?.addRange(range);
      document.dispatchEvent(new Event("selectionchange"));
      await vi.waitFor(() => {
        expect(target.querySelector('[data-testid="comment-action"]')).not.toBeNull();
      });
      (target.querySelector('[data-testid="comment-action"]') as HTMLElement).click();
      await vi.waitFor(() => {
        expect(target.querySelector('[data-testid="comment-composer"]')).not.toBeNull();
      });
      const composerEl = target.querySelector('[data-testid="comment-composer"]') as HTMLElement;
      expect(topOf(composerEl)).toBe(148 + 36); // below the action, above nothing to flip for
      destroy();
    } finally {
      Range.prototype.getBoundingClientRect = realRect;
    }
  });

  it("a locked (dirty) pane suspends overlays and surfaces the note", () => {
    const { target, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: rows(comment({ id: "c-1", from: "L3-C5", to: "L3-C8" })),
      locked: true,
    });
    expect(target.querySelector('[data-testid="comments-locked"]')).not.toBeNull();
    expect(target.querySelector("mark.cmt-mark")).toBeNull();
    destroy();
  });

  it("surfaces the server's extraction-wins warning from the POST payload", async () => {
    const toasts: string[] = [];
    const { target, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: "# T\n\nhello world\n",
      comments: [],
      onToast: (text: string) => toasts.push(text),
    });
    const host = target.querySelector(".cdoc-host") as HTMLElement;
    const node = [...host.querySelectorAll("*")].find((el) => el.textContent === "hello world");
    const textNode = node?.firstChild as Text;
    expect(textNode).toBeDefined();
    const range = document.createRange();
    range.setStart(textNode, 0);
    range.setEnd(textNode, 5);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
    document.dispatchEvent(new Event("selectionchange"));
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="comment-action"]')).not.toBeNull();
    });
    (target.querySelector('[data-testid="comment-action"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="comment-composer"]')).not.toBeNull();
    });
    fetchMock.mockResolvedValueOnce(
      jsonResponse(
        {
          ok: true,
          data: {
            ...comment({ id: "c-8", from: "L3-C1", to: "L3-C6", src_text: "hello" }),
            warning: "extraction wins (stored src_text \"hello\")",
          },
        },
        200,
      ),
    );
    const input = target.querySelector('[data-testid="comment-composer-text"]') as HTMLTextAreaElement;
    input.value = "note";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await vi.waitFor(() => {
      const saveBtn = target.querySelector('[data-testid="comment-composer-save"]') as HTMLButtonElement;
      expect(saveBtn.disabled).toBe(false);
    });
    (target.querySelector('[data-testid="comment-composer-save"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(toasts.length).toBe(1);
    });
    expect(toasts[0]).toContain("extraction wins");
    destroy();
  });
});

describe("CommentableDoc TCK-0099 surfaces", () => {
  beforeEach(() => {
    vi.stubGlobal("fetch", vi.fn());
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.innerHTML = "";
  });

  it("the marker tooltip is the comment's first line; resolved rows hide unless showResolved", () => {
    const rows = [
      comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat", text: "About the cat\nmore" }),
      comment({ id: "c-2", from: "L3-C9", to: "L3-C14", src_text: "jumps", text: "old", status: "closed" }),
    ];
    const hidden = mountInto(CommentableDoc, { id: "TST-0001", target: "desc", content: FIXTURE, comments: rows, showResolved: false });
    const marker = hidden.target.querySelector('[data-testid="comment-marker"][data-comment-id="c-1"]') as HTMLElement;
    expect(marker.title).toBe("About the cat");
    expect(hidden.target.querySelector('[data-comment-id="c-2"]')).toBeNull();
    hidden.destroy();
    const shown = mountInto(CommentableDoc, { id: "TST-0001", target: "desc", content: FIXTURE, comments: rows, showResolved: true });
    expect(
      (shown.target.querySelector('[data-testid="comment-marker"][data-comment-id="c-2"]') as HTMLElement).title,
    ).toBe("old (resolved)");
    shown.destroy();
  });

  it("the popover's resolve action reads Resolve; a resolved thread reads resolved + Reopen; ✕ dismisses", async () => {
    const { target, instance, destroy } = mountInto(CommentableDoc, {
      id: "TST-0001",
      target: "desc",
      content: FIXTURE,
      comments: [
        comment({ id: "c-1", from: "L3-C5", to: "L3-C8", src_text: "cat" }),
        comment({ id: "c-2", from: "L3-C9", to: "L3-C14", src_text: "jumps", status: "closed" }),
      ],
    });
    expect(instance.openThreadFor("c-1")).toBe(true);
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="thread-close"]')?.textContent?.trim()).toBe("Resolve");
    });
    expect(target.querySelector('[data-testid="thread-dismiss"]')?.getAttribute("aria-label")).toBe("dismiss");
    (target.querySelector('[data-testid="thread-dismiss"]') as HTMLElement).click();
    expect(instance.openThreadFor("c-2")).toBe(true);
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="thread-status"]')?.textContent).toBe("resolved");
    });
    expect(target.querySelector('[data-testid="thread-reopen"]')?.textContent?.trim()).toBe("Reopen");
    expect(instance.openThreadFor("c-missing")).toBe(false);
    destroy();
  });

  it("a mid-word selection opens the composer on the snapped word", async () => {
    const { target, destroy } = mountInto(CommentableDoc, { id: "TST-0001", target: "desc", content: FIXTURE, comments: [] });
    const host = target.querySelector(".cdoc-host") as HTMLElement;
    const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
    let node: Node | null = null;
    while ((node = walker.nextNode())) {
      if ((node as Text).data.includes("The cat jumps on the table.")) break;
    }
    const text = (node as Text).data;
    const start = text.indexOf("jumps");
    const range = document.createRange();
    range.setStart(node as Text, start + 1); // "ump" inside "jumps"
    range.setEnd(node as Text, start + 4);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    document.dispatchEvent(new Event("selectionchange"));
    await vi.waitFor(() => {
      expect(target.querySelector('[data-testid="comment-action"]')).not.toBeNull();
    });
    expect(target.querySelector('[data-testid="comment-action"]')?.classList.contains("tk-btn-secondary")).toBe(true);
    (target.querySelector('[data-testid="comment-action"]') as HTMLElement).click();
    await vi.waitFor(() => {
      expect(
        target.querySelector('[data-testid="comment-composer-quote"]')?.getAttribute("data-range"),
      ).toBe("L3-C9→L3-C14");
    });
    expect(target.querySelector('[data-testid="comment-composer-quote"]')?.textContent).toContain("jumps");
    destroy();
  });
});
