// lib/markdown/leaves.ts, tested directly (TCK-4mks): render.ts reaches
// extractLeaves through markdown.test.ts; here the leaf walk itself — one
// case per leaf kind over a real remark parse (the same pipeline
// render.ts runs), every span checked against the source
// (`doc.slice(srcStart, srcEnd)`), plus the image warning and the
// position-less / fallback branches over hand-built trees.

import { describe, expect, it } from "vitest";
import { unified } from "unified";
import remarkParse from "remark-parse";
import remarkGfm from "remark-gfm";
import { extractLeaves, type LeafDesc, type MdnsNode } from "../src/lib/markdown/leaves.ts";

function parse(doc: string): MdnsNode {
  return unified().use(remarkParse).use(remarkGfm).parse(doc) as unknown as MdnsNode;
}

function leavesOf(doc: string): { leaves: LeafDesc[]; warnings: string[] } {
  return extractLeaves(doc, parse(doc));
}

/** Each leaf as [kind, source slice, rendered] — the slice is the proof
 * that the offsets map back into `doc`. */
function spans(doc: string, leaves: LeafDesc[]): Array<[string, string, string]> {
  return leaves.map((leaf) => [leaf.kind, doc.slice(leaf.srcStart, leaf.srcEnd), leaf.rendered]);
}

describe("extractLeaves over a remark parse", () => {
  it("plain text: one verbatim leaf per paragraph, in document order", () => {
    const doc = "first para\n\nsecond para\n";
    const { leaves, warnings } = leavesOf(doc);
    expect(spans(doc, leaves)).toEqual([
      ["text", "first para", "first para"],
      ["text", "second para", "second para"],
    ]);
    expect(warnings).toEqual([]);
  });

  it("nested emphasis: the walk descends, leaves exclude the markers", () => {
    const doc = "a *b **c** d* e";
    const { leaves } = leavesOf(doc);
    expect(spans(doc, leaves)).toEqual([
      ["text", "a ", "a "],
      ["text", "b ", "b "],
      ["text", "c", "c"],
      ["text", " d", " d"],
      ["text", " e", " e"],
    ]);
  });

  it("inlineCode: the span sits between the backtick runs (single and double)", () => {
    const doc = "run `ls -la` and ``a ` b`` now";
    const { leaves } = leavesOf(doc);
    const code = leaves.filter((leaf) => leaf.kind === "inlineCode");
    expect(spans(doc, code)).toEqual([
      ["inlineCode", "ls -la", "ls -la"],
      ["inlineCode", "a ` b", "a ` b"], // a double run fences a lone backtick
    ]);
  });

  it("fenced code: the span is the interior between the fence lines", () => {
    const doc = "intro\n\n```rust\nfn main() {}\nlet x = 1;\n```\n";
    const { leaves } = leavesOf(doc);
    const code = leaves.find((leaf) => leaf.kind === "code");
    expect(code).toBeDefined();
    expect(doc.slice(code!.srcStart, code!.srcEnd)).toBe("fn main() {}\nlet x = 1;");
    expect(code!.rendered).toBe("fn main() {}\nlet x = 1;");
  });

  it("html: block and inline html are raw-span leaves", () => {
    const doc = "<div>block</div>\n\ntext <b>bold</b> after\n";
    const { leaves } = leavesOf(doc);
    const html = leaves.filter((leaf) => leaf.kind === "html");
    expect(spans(doc, html)).toEqual([
      ["html", "<div>block</div>", "<div>block</div>"],
      ["html", "<b>", "<b>"],
      ["html", "</b>", "</b>"],
    ]);
  });

  it("surrogate pairs: offsets are UTF-16 code units into the doc", () => {
    const doc = "🦀 crab `🦀` done";
    const { leaves } = leavesOf(doc);
    for (const [, slice, rendered] of spans(doc, leaves)) expect(slice).toBe(rendered);
    expect(leaves.map((leaf) => leaf.kind)).toEqual(["text", "inlineCode", "text"]);
  });

  it("images warn (alt text is not mappable) and contribute no leaf", () => {
    const doc = "see ![a crab](crab.png) here";
    const { leaves, warnings } = leavesOf(doc);
    expect(warnings).toEqual(['image alt text is not mappable: "a crab"']);
    expect(spans(doc, leaves)).toEqual([
      ["text", "see ", "see "],
      ["text", " here", " here"],
    ]);
  });
});

describe("extractLeaves over hand-built trees (the defensive branches)", () => {
  const at = (start: number, end: number) => ({ start: { offset: start }, end: { offset: end } });

  it("text/html without offsets are skipped; an image without alt warns with an empty string", () => {
    const tree: MdnsNode = {
      type: "root",
      children: [
        { type: "paragraph", children: [{ type: "text", value: "x" }, { type: "html", value: "<i>", position: null }] },
        { type: "image", alt: null },
      ],
    };
    expect(extractLeaves("x", tree)).toEqual({ leaves: [], warnings: ['image alt text is not mappable: ""'] });
  });

  it("code whose value does not follow the first newline falls back to the first occurrence", () => {
    // An indented block: the node span starts AT the indent, so the
    // first-newline rule misses and the in-span search finds the value.
    const doc = "    indented\n";
    const tree: MdnsNode = { type: "root", children: [{ type: "code", value: "indented", position: at(0, 12) }] };
    const { leaves } = extractLeaves(doc, tree);
    expect(spans(doc, leaves)).toEqual([["code", "indented", "indented"]]);
  });

  it("code with no position, or a value outside its span, yields no leaf", () => {
    const doc = "```\nabc\n```";
    const tree: MdnsNode = {
      type: "root",
      children: [
        { type: "code", value: "abc" },
        { type: "code", value: "zzz", position: at(0, doc.length) },
      ],
    };
    expect(extractLeaves(doc, tree).leaves).toEqual([]);
  });

  it("inlineCode without matching backtick runs keeps the whole span", () => {
    const doc = "`unclosed";
    const tree: MdnsNode = { type: "root", children: [{ type: "inlineCode", value: "unclosed", position: at(0, 9) }] };
    expect(extractLeaves(doc, tree).leaves).toEqual([
      { kind: "inlineCode", srcStart: 0, srcEnd: 9, rendered: "unclosed" },
    ]);
  });

  it("a root without children is empty", () => {
    expect(extractLeaves("", { type: "root" })).toEqual({ leaves: [], warnings: [] });
  });
});
