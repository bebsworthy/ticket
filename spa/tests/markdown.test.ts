// MarkdownView / the ported renderer (ADR 0001 §3.1, `.mjs`→TS port
// policy): by-construction DOM is THE sanitization acceptance — raw HTML
// never becomes markup, unsafe schemes never become anchors, links are
// forced `target=_blank rel=noopener`, and a source-scan keeps
// `innerHTML`/`{@html}` out of the codebase entirely (test-enforced ban,
// spec "Markdown & security"). The fixture is the spike's tricky-cases
// set: GFM table, fenced code, escapes, entities, CJK/astral, raw HTML,
// hostile links, a markdown image (the documented unmappable-leaf case).

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { mountInto } from "./helpers.ts";
import MarkdownView from "../src/components/MarkdownView.svelte";
import { renderDocument, safeUrl } from "../src/lib/markdown/render.ts";
import {
  canonicalizeDocument,
  DocMap,
  RenderContext,
} from "../src/lib/markdown/anchor.ts";

// Shared verbatim block (one spelling, reused by fixture AND assertion —
// byte-identity by construction, immune to look-alike code points). mdast
// strips the fence's final newline from the code value, hence no trailing
// \n here either.
const RUST_BLOCK = "// emoji inside a rust comment: 🎉\nlet flag = '🇸🇪';";

const FIXTURE = [
  "# Spec §4.2 — the long line",
  "",
  "Escapes stay literal: \\*not emphasis\\* and entity &amp; becomes &.",
  "",
  "| status | color | note |",
  "| --- | --- | --- |",
  "| todo | blue | first |",
  "| doing | amber | second |",
  "",
  "```rust",
  ...RUST_BLOCK.split("\n"),
  "```",
  "",
  "CJK run: 你好世界 — surrogate pair: 😀 ZWJ: 👨‍👩‍👧",
  "",
  "> a blockquote with `inline code`",
  "",
  "<script>alert('pwn')</script>",
  "",
  "<img src=x onerror=alert(1)>",
  "",
  "[fine](https://example.com/a?b=c) and [evil](javascript:alert(1))",
  "",
  "![alt text never maps](img/i.png)",
  "",
  "![evil img](javascript:alert(1)) and ![data img](data:text/html,<script>)",
  "",
  "1. ordered",
  "2. items",
].join("\n");

describe("source-scan: the innerHTML/{@html} ban is test-enforced", () => {
  it("no src file assigns innerHTML/outerHTML, uses insertAdjacentHTML, or {@html}", () => {
    // vitest/jsdom serves modules over http, so import.meta.url is not a
    // file URL here — walk from the process cwd (vitest runs in spa/).
    const root = resolve(process.cwd(), "src");
    const files: string[] = [];
    const walk = (dir: string) => {
      for (const entry of readdirSync(dir)) {
        const full = join(dir, entry);
        if (statSync(full).isDirectory()) walk(full);
        else if (/\.(ts|svelte)$/.test(full)) files.push(full);
      }
    };
    walk(root);
    files.push(resolve(process.cwd(), "index.html"));
    expect(files.length).toBeGreaterThan(25);
    for (const file of files) {
      const text = readFileSync(file, "utf8");
      expect(text, `${file} must not assign innerHTML`).not.toMatch(/\.innerHTML\s*=/);
      expect(text, `${file} must not assign outerHTML`).not.toMatch(/\.outerHTML\s*=/);
      expect(text, `${file} must not use insertAdjacentHTML`).not.toMatch(/insertAdjacentHTML/);
      expect(text, `${file} must not use {@html}`).not.toMatch(/\{@html/);
    }
  });
});

describe("renderDocument: sanitization by construction", () => {
  const result = renderDocument(FIXTURE, document);

  it("renders the structural markdown", () => {
    expect(result.root.querySelectorAll("h1")).toHaveLength(1);
    expect(result.root.querySelectorAll("table")).toHaveLength(1);
    expect(result.root.querySelectorAll("th")).toHaveLength(3);
    expect(result.root.querySelectorAll("td")).toHaveLength(6);
    expect(result.root.querySelectorAll("blockquote")).toHaveLength(1);
    expect(result.root.querySelectorAll("ol")).toHaveLength(1);
    expect(result.root.querySelectorAll("li")).toHaveLength(2);
  });

  it("renders code fences verbatim (emoji included)", () => {
    const code = result.root.querySelector("pre code");
    expect(code?.textContent).toBe(RUST_BLOCK);
  });

  it("decodes entities and keeps the escaped chars' rendered form", () => {
    const text = result.root.textContent ?? "";
    expect(text).toContain("*not emphasis*"); // \* escaped -> literal *
    expect(text).toContain("entity & becomes &"); // &amp; decoded
    expect(text).toContain("你好世界");
    expect(text).toContain("😀");
  });

  it("raw HTML renders as TEXT — never markup", () => {
    expect(result.root.querySelector("script")).toBeNull();
    // Exactly ONE img: the MARKDOWN image. The raw `<img onerror=…>` is
    // text inside pre.raw-html, never an element.
    const imgs = result.root.querySelectorAll("img");
    expect(imgs).toHaveLength(1);
    expect(imgs[0]?.getAttribute("src")).toBe("img/i.png");
    const text = result.root.textContent ?? "";
    expect(text).toContain("alert('pwn')");
    expect(text).toContain("<img src=x onerror=alert(1)>");
    const rawBlocks = result.root.querySelectorAll("pre.raw-html");
    expect(rawBlocks.length).toBeGreaterThanOrEqual(1);
  });

  it("safe links are anchors forced target=_blank rel=noopener", () => {
    const anchors = [...result.root.querySelectorAll("a")];
    expect(anchors).toHaveLength(1); // the javascript: one is NOT an anchor
    const fine = anchors[0];
    expect(fine?.getAttribute("href")).toBe("https://example.com/a?b=c");
    expect(fine?.getAttribute("target")).toBe("_blank");
    expect(fine?.getAttribute("rel")).toBe("noopener");
  });

  it("unsafe schemes render as inert text, never clickable", () => {
    const evil = result.root.querySelector("span.unsafe-link");
    expect(evil?.textContent).toBe("evil");
    const hrefs = [...result.root.querySelectorAll("a")].map((a) => a.getAttribute("href"));
    expect(hrefs.some((href) => href?.startsWith("javascript:"))).toBe(false);
  });

  it("consumed every leaf; image alt text is not a warning (TCK-d8az)", () => {
    expect(result.warnings).not.toContain(
      expect.stringMatching(/leaf consumption mismatch/),
    );
    expect(result.warnings.some((w) => w.includes("alt text"))).toBe(false);
    // The markdown image still renders (DOM-built src/alt only).
    expect(result.root.querySelector("img")?.getAttribute("alt")).toBe(
      "alt text never maps",
    );
  });

  it("image src runs through the same scheme guard as links (TCK-0024 fold-in)", () => {
    // Exactly ONE img — the safe one. The javascript:/data: images render
    // NOTHING (no element, no injected src); each drop is warned.
    const imgs = [...result.root.querySelectorAll("img")];
    expect(imgs).toHaveLength(1);
    expect(imgs[0]?.getAttribute("src")).toBe("img/i.png");
    const srcs = imgs.map((img) => img.getAttribute("src") ?? "");
    expect(srcs.some((src) => src.startsWith("javascript:"))).toBe(false);
    expect(srcs.some((src) => src.startsWith("data:"))).toBe(false);
    expect(result.warnings.some((w) => w.includes("unsafe image scheme skipped: javascript:alert(1)"))).toBe(true);
    expect(result.warnings.some((w) => w.includes("unsafe image scheme skipped: data:text/html,<script>"))).toBe(true);
    // No untracked text: the unsafe images' alt labels are NOT in the DOM.
    expect(result.root.textContent).not.toContain("evil img");
    expect(result.root.textContent).not.toContain("data img");
  });
});

describe("safeUrl", () => {
  it("allows http, https, mailto, relative and fragment URLs", () => {
    for (const url of [
      "https://example.com",
      "http://example.com/a",
      "mailto:a@b.c",
      "/api/x",
      "../rel",
      "#frag",
      "//example.com/protocol-relative",
      "?query=1",
    ]) {
      expect(safeUrl(url), url).toBe(true);
    }
  });

  it("refuses script-y and unknown schemes (case-insensitive)", () => {
    for (const url of [
      "javascript:alert(1)",
      "JavaScript:x",
      "vbscript:x",
      "data:text/html,<script>",
      "file:///etc/passwd",
      "unknown-scheme:whatever",
    ]) {
      expect(safeUrl(url), url).toBe(false);
    }
  });
});

describe("the anchor core (port spot checks)", () => {
  it("canonicalizeDocument mirrors the Rust rules", () => {
    expect(canonicalizeDocument("a\r\nb\rc\n\n\n")).toBe("a\nb\nc\n");
    expect(canonicalizeDocument("﻿BOM")).toBe("BOM\n");
    expect(canonicalizeDocument("")).toBe("");
    expect(canonicalizeDocument("no newline")).toBe("no newline\n");
  });

  it("DocMap anchors follow the CLI geometry (1-based, inclusive ranges)", () => {
    const map = new DocMap("ab\ncdé\n");
    expect(map.anchorAt(0)).toEqual({ line: 1, char: 1 });
    expect(map.anchorAt(2)).toEqual({ line: 1, char: 3 }); // é is 1 char
    expect(map.anchorAt(3)).toEqual({ line: 2, char: 1 }); // after the \n
    expect(map.anchorAt(99)).toEqual({ line: 2, char: 4 }); // clamps to end
  });

  it("a selection over rendered text resolves to the exact source span", () => {
    const doc = "# Hello *world* and `code`\n";
    const result = renderDocument(doc, document);
    const ctx = new RenderContext(result.doc, result.leaves);
    const world = result.leaves.find((leaf) => leaf.node.data === "world");
    expect(world).toBeDefined();
    const range = document.createRange();
    range.selectNodeContents(world!.node);
    const anchor = ctx.selectionToAnchor(range);
    // "# Hello *world*...": w is char 10 (1-based), the span is 5 chars.
    expect(anchor.from).toBe("L1-C10");
    expect(anchor.to).toBe("L1-C15");
    expect(anchor.src_text).toBe("world");
  });
});

describe("renderDocument asset rewrites (TCK-0088)", () => {
  it("rewrites canonical assets/<name> image refs through the map", () => {
    const urls = new Map([["shot.png", "/api/projects/TCK/tasks/TCK-0001/assets/a-000001"]]);
    const { target, destroy } = mountInto(MarkdownView, {
      source: "![cap](assets/shot.png)",
      assetUrls: urls,
    });
    const img = target.querySelector(".md-render img");
    expect(img?.getAttribute("src")).toBe("/api/projects/TCK/tasks/TCK-0001/assets/a-000001");
    expect(img?.getAttribute("alt")).toBe("cap");
    destroy();
  });

  it("a dangling asset ref renders nothing and warns (never a silent 404 img)", () => {
    const { target, destroy } = mountInto(MarkdownView, {
      source: "![cap](assets/missing.png)",
      assetUrls: new Map(),
    });
    expect(target.querySelector(".md-render img")).toBeNull();
    expect(target.querySelector('[data-testid="md-warnings"]')?.textContent).toContain(
      "unresolved asset reference",
    );
    destroy();
  });

  it("asset LINKS rewrite through the same map (TCK-nmah, q-a513ak4)", () => {
    const urls = new Map([["spec sheet.pdf", "/api/projects/ALP/tasks/ALP-0001/assets/a-000002"]]);
    const { target, destroy } = mountInto(MarkdownView, {
      source: "[the spec](assets/spec%20sheet.pdf) and [gone](assets/missing.pdf)",
      assetUrls: urls,
    });
    const links = target.querySelectorAll<HTMLAnchorElement>(".md-render a");
    expect(links).toHaveLength(2);
    expect(links[0]?.getAttribute("href")).toBe("/api/projects/ALP/tasks/ALP-0001/assets/a-000002");
    expect(links[0]?.target).toBe("_blank");
    // Unmapped: the label still renders as a link, href as written.
    expect(links[1]?.getAttribute("href")).toBe("assets/missing.pdf");
    destroy();
  });

  it("non-asset image srcs keep the plain scheme-guard path", () => {
    const { target, destroy } = mountInto(MarkdownView, {
      source: "![ext](img/x.png)",
      assetUrls: new Map(),
    });
    expect(target.querySelector(".md-render img")?.getAttribute("src")).toBe("img/x.png");
    destroy();
  });
});

describe("MarkdownView component", () => {
  it("mounts the rendered tree", () => {
    const { target, destroy } = mountInto(MarkdownView, { source: FIXTURE });
    const rendered = target.querySelector(".md-render");
    expect(rendered).not.toBeNull();
    expect(rendered?.querySelector("script")).toBeNull();
    expect(rendered?.querySelectorAll("table")).toHaveLength(1);
    destroy();
  });

  it("an image with alt text renders with no md-warnings (TCK-d8az)", () => {
    const { target, destroy } = mountInto(MarkdownView, { source: "see ![the gradient](img/g.png) here" });
    expect(target.querySelector(".md-render img")?.getAttribute("alt")).toBe("the gradient");
    expect(target.querySelector('[data-testid="md-warnings"]')).toBeNull();
    destroy();
  });

  it("re-renders when the source changes (fresh mount)", () => {
    const first = mountInto(MarkdownView, { source: "# one" });
    expect(first.target.querySelector("h1")?.textContent).toBe("one");
    first.destroy();
    const second = mountInto(MarkdownView, { source: "## two" });
    expect(second.target.querySelector("h2")?.textContent).toBe("two");
    second.destroy();
  });

  it("an empty source renders nothing and warns nothing", () => {
    const { target, destroy } = mountInto(MarkdownView, { source: "" });
    expect(target.querySelector(".md-render")?.children.length).toBe(0);
    expect(target.querySelector('[data-testid="md-warnings"]')).toBeNull();
    destroy();
  });
});
