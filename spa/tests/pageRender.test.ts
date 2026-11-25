// The renderer's project-document mode (TCK-k59a, `options.page`): links and
// images through the page's hooks, heading ids and anchors, raw HTML, front
// matter; and that every character shown is mapped to its source, which
// comments will anchor to.

import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { RenderContext, type RenderedLeaf } from "../src/lib/markdown/anchor.ts";
import { renderDocument, type LinkTarget, type PageHooks, type RenderResult } from "../src/lib/markdown/render.ts";
import { findAnchor, slug, Slugs } from "../src/lib/markdown/slugs.ts";

const targets: Record<string, LinkTarget> = {
  "a.md": { kind: "page", href: "/TCK/docs/a.md" },
  "x.rs": { kind: "page", href: "/TCK/docs/x.rs", file: true },
  "gone.md": { kind: "broken", why: "gone.md: not found" },
  "#top": { kind: "fragment", fragment: "top" },
};
const hooks: PageHooks = {
  resolveLink: (href) => targets[href] ?? { kind: "external", href },
  resolveImage: (src) => (src === "missing.png" ? null : `/raw/${src}`),
};
const render = (source: string): RenderResult => renderDocument(source, document, { page: hooks });
const renderTicket = (source: string): RenderResult => renderDocument(source, document);

/** Every leaf's characters are the source's at the offsets they map to
 * (`decoded`: those the parser decoded are left out). */
function mapped(result: RenderResult): string[] {
  const wrong: string[] = [];
  for (const leaf of result.leaves) {
    const { renderCharToSrc, rChars } = leaf.align;
    rChars.forEach((char, i) => {
      const at = renderCharToSrc[i] as number;
      if (!result.doc.startsWith(char, at) && result.doc[at] !== "&") {
        wrong.push(`${JSON.stringify(char)} at ${at} of ${JSON.stringify(leaf.node.data.slice(0, 40))}`);
      }
    });
  }
  return wrong;
}

/** All text in the DOM is a leaf's. */
function untracked(result: RenderResult): string {
  const nodes = new Set<Node>(result.leaves.map((leaf) => leaf.node));
  const walker = document.createTreeWalker(result.root, NodeFilter.SHOW_TEXT);
  let text = "";
  while (walker.nextNode()) if (!nodes.has(walker.currentNode)) text += (walker.currentNode as Text).data;
  return text;
}

function rangeOf(leaf: RenderedLeaf, from: number, to: number): Range {
  const range = document.createRange();
  range.setStart(leaf.node, from);
  range.setEnd(leaf.node, to);
  return range;
}

/** The text a stored span marks. */
function marked(context: RenderContext, from: string, to: string): string {
  const { pieces } = context.anchorToPieces(from, to);
  return pieces.map((piece) => piece.leaf.align.rChars.slice(piece.rStart, piece.rEnd).join("")).join("");
}

/** Every word, selected: its source text is the word's (one the parser
 * decoded aside), and the stored span marks the word. */
function roundTrip(result: RenderResult): string[] {
  const context = new RenderContext(result.doc, result.leaves);
  const wrong: string[] = [];
  for (const leaf of result.leaves) {
    for (const word of leaf.node.data.matchAll(/\S+/g)) {
      const span = context.selectionToAnchor(rangeOf(leaf, word.index, word.index + word[0].length));
      if (marked(context, span.from, span.to) !== word[0]) wrong.push(`${word[0]} marks another`);
      if (span.src_text.trimEnd() !== word[0] && !/[&\\]/.test(span.src_text)) wrong.push(`${word[0]} is ${span.src_text}`);
    }
  }
  return wrong;
}

function sound(source: string, renderer = render): RenderResult {
  const result = renderer(source);
  expect(result.warnings).toEqual([]);
  expect(mapped(result)).toEqual([]);
  expect(roundTrip(result)).toEqual([]);
  expect(untracked(result)).toBe("");
  return result;
}

describe("slugs are GitHub's", () => {
  it.each([
    ["Goals", "goals"],
    ["1. What it is", "1-what-it-is"],
    ["§7 HTTP server — routes", "7-http-server--routes"],
    ["C++ & Rust: `unwrap()`?", "c--rust-unwrap"],
    ["snake_case and kebab-case", "snake_case-and-kebab-case"],
    ["Überblick: naïve café", "überblick-naïve-café"],
    ["日本語 見出し", "日本語-見出し"],
    ["  two  spaces", "--two--spaces"],
    ["emoji 🎉 here", "emoji--here"],
    ["100%", "100"],
    ["a/b.md", "abmd"],
    ["Don't", "dont"],
  ])("%s", (text, expected) => {
    expect(slug(text)).toBe(expected);
  });

  it("numbers duplicates", () => {
    const slugs = new Slugs();
    expect(["A", "a", "A", "A-1", "a"].map((text) => slugs.next(text))).toEqual(["a", "a-1", "a-2", "a-1-1", "a-3"]);
  });
});

describe("heading ids and anchors", () => {
  it("are prefixed, and found by their fragment", () => {
    const { root } = sound("# `code` *and* [link](a.md)\n\n## Goals\n\n## Goals\n\nsee <a id=\"Here\"></a>this\n\n<a name=\"old\"></a>\n\nafter\n");
    expect([...root.querySelectorAll("h1, h2")].map((el) => el.id)).toEqual(["doc-code-and-link", "doc-goals", "doc-goals-1"]);
    expect(findAnchor(root, "goals-1")?.tagName).toBe("H2");
    expect(findAnchor(root, "GOALS")?.id).toBe("doc-goals");
    expect(findAnchor(root, "Here")?.className).toBe("md-anchor");
    expect(findAnchor(root, "old")).not.toBeNull();
    expect(findAnchor(root, "%E0%A4%A")).toBeNull();
    expect(findAnchor(root, "")).toBeNull();
  });

  it("the first of two names wins", () => {
    const { root } = render("<a id=\"x\"></a>\n\n# X\n");
    expect(root.querySelectorAll("#doc-x")).toHaveLength(1);
    expect(findAnchor(root, "x")?.tagName).toBe("SPAN");
  });
});

describe("links and images", () => {
  it("each kind of target", () => {
    const { root } = sound(
      "[a](a.md) [x](x.rs) [gone](gone.md) [top](#top) [ext](https://example.com) [mail](mailto:a@example.com) [bad](javascript:alert(1))\n",
    );
    const [a, x, gone, top, ext, mail] = [...root.querySelectorAll("a")];
    expect([a!.getAttribute("href"), a!.className, a!.target]).toEqual(["/TCK/docs/a.md", "md-page", ""]);
    expect([x!.getAttribute("href"), x!.className]).toEqual(["/TCK/docs/x.rs", "md-page md-file"]);
    expect([gone!.hasAttribute("href"), gone!.className, gone!.title]).toEqual([false, "md-broken", "gone.md: not found"]);
    expect([top!.getAttribute("href"), top!.className]).toEqual(["#top", "md-fragment"]);
    expect([ext!.className, ext!.target, ext!.rel]).toEqual(["md-ext", "_blank", "noopener"]);
    expect([mail!.className, mail!.target]).toEqual(["", "_blank"]);
    expect(root.querySelector(".unsafe-link")?.textContent).toBe("bad");
  });

  it("references and footnotes", () => {
    const { root } = sound("[one][r], [r], ![pic][i] and a note[^n].\n\n[r]: a.md \"the title\"\n[i]: b.png\n\n[^n]: The *note*.\n");
    expect([...root.querySelectorAll("a.md-page")].map((el) => [el.textContent, (el as HTMLElement).title])).toEqual([
      ["one", "the title"],
      ["r", "the title"],
    ]);
    expect(root.querySelector("img")?.getAttribute("src")).toBe("/raw/b.png");
    const ref = root.querySelector<HTMLElement>("a.md-footnote-ref");
    expect([ref?.getAttribute("href"), ref?.dataset.label, ref?.textContent]).toEqual(["#fn-n", "n", ""]);
    expect(findAnchor(root, "fn-n")?.textContent).toBe("The note.");
  });

  it("images: the raw route, an alt text without one, remote ones on a click", () => {
    const { root } = render("![a](img/a.png) ![b](missing.png) ![c](https://example.com/c.png) ![d](data:image/png;base64,x)\n");
    const images = [...root.querySelectorAll("img")];
    expect(images.map((el) => [el.getAttribute("src"), el.alt])).toEqual([
      ["/raw/img/a.png", "a"],
      [null, "b"],
    ]);
    expect(root.querySelector(".md-remote-img")).not.toBeNull();
  });
});

describe("raw HTML", () => {
  it("comments, bare anchors and <br> are hidden leaves; the rest shows as text", () => {
    const { root, leaves } = sound(
      "one<br>two<br/>three <!-- inline --> <a id=\"x\"></a> <kbd>k</kbd> <a href=\"a.md\">link</a>\n\n<!-- a\nblock -->\n\n<details>\nshown\n</details>\n",
    );
    expect(root.querySelectorAll("br")).toHaveLength(2);
    expect([...root.querySelectorAll(".md-hidden")].map((el) => el.textContent)).toEqual([
      "<br>",
      "<br/>",
      "<!-- inline -->",
      '<a id="x">',
      "</a>",
      "<!-- a\nblock -->",
    ]);
    expect([...root.querySelectorAll(".raw-inline")].map((el) => el.textContent)).toEqual([
      "<kbd>",
      "</kbd>",
      '<a href="a.md">',
      "</a>",
    ]);
    expect(root.querySelector("pre.raw-html")?.textContent).toContain("<details>");
    expect(root.querySelector("kbd, details, a[href]")).toBeNull();
    expect(leaves.every((leaf) => leaf.srcEnd > leaf.srcStart)).toBe(true);
  });

  it("no markup of a file enters the DOM, nor an id of the app", () => {
    const { root } = render("<script>alert(1)</script>\n\n<a id=\"app\" onclick=\"x()\"></a>\n\n<img src=x onerror=alert(1)>\n");
    expect(root.querySelector("script, img, [onclick]")).toBeNull();
    expect([...root.querySelectorAll("[id]")].every((el) => el.id.startsWith("doc-"))).toBe(true);
  });
});

describe("what the source maps to", () => {
  it("front matter is a code block", () => {
    const { root, leaves } = sound("---\nname: x\nlist: [a]\n---\n\n# Title\n");
    expect(root.querySelector("pre.md-front-matter code")?.textContent).toBe("name: x\nlist: [a]");
    expect(root.querySelector("hr")).toBeNull();
    expect(leaves[0]?.srcStart).toBe(4);
  });

  it("only at the start, and only closed", () => {
    expect(render("# T\n\n---\nname: x\n---\n").root.querySelector(".md-front-matter")).toBeNull();
    expect(render("---\nname: x\n").root.querySelector(".md-front-matter")).toBeNull();
  });

  it("tables, tasks, html in a table", () => {
    const { root } = sound("| a | b |\n|---|---|\n| `x` | y<br>z |\n\n- [ ] open\n- [x] done\n");
    expect(root.querySelectorAll("td br")).toHaveLength(1);
  });

  it("this repository's documents render without a warning", () => {
    const repo = resolve(import.meta.dirname, "../..");
    const files = ["README.md", "AGENTS.md", "CHANGELOG.md"].map((name) => join(repo, name));
    for (const folder of ["docs", "docs/adr", "research"]) {
      for (const name of readdirSync(join(repo, folder))) if (name.endsWith(".md")) files.push(join(repo, folder, name));
    }
    expect(files.length).toBeGreaterThan(10);
    for (const file of files) {
      const result = render(readFileSync(file, "utf8"));
      expect(result.warnings, file).toEqual([]);
      expect(untracked(result), file).toBe("");
      expect(mapped(result).slice(0, 3), file).toEqual([]);
    }
  });
});

// The same for a ticket's text (TCK-js4j).
describe.each([
  ["a project document", render],
  ["a ticket's text", renderTicket],
])("what the source of %s maps to", (_, renderer) => {
  const mappedSound = (source: string): RenderResult => sound(source, renderer);

  it("code in lists and quotes, indented code, empty code", () => {
    const { root } = mappedSound(
      "- item\n\n  ```js\n  const a = 1;\n    let b;\n  ```\n\n> ~~~\n> quoted\n>\n> more\n> ~~~\n\n    indented\n      deeper\n\n```\n```\n\nafter `code`\n",
    );
    expect([...root.querySelectorAll("pre")].map((el) => el.textContent)).toEqual([
      "const a = 1;\n  let b;",
      "quoted\n\nmore",
      "indented\n  deeper",
      "",
    ]);
    expect(root.lastElementChild?.textContent).toBe("after code");
  });

  it("wrapped lines of lists and quotes, trailing spaces, entities and escapes", () => {
    const { doc, leaves } = mappedSound(
      "- first line \n  second &amp; *third\n  fourth*\n\n> quoted\n> again \\* star\n> &gt; more\n\nsee www.example.com and a@example.com\n",
    );
    const context = new RenderContext(doc, leaves);
    const leaf = leaves.find((each) => each.node.data.startsWith("quoted"))!;
    const at = leaf.node.data.indexOf("star");
    expect(context.selectionToAnchor(rangeOf(leaf, at, at + 4)).src_text).toBe("star");
  });

  it("wider and nested prefixes, several scripts", () => {
    const { doc, leaves } = mappedSound(
      "10. 项目 😀 one\n    看板 😀 two\n    - deeper\n      three 👨‍👩‍👧 four\n    > - in a quote\n    >   five\nlazy six\n\n- a line\\\n  broken  \n  twice\n\n> > deep\n>> seven\n",
    );
    const context = new RenderContext(doc, leaves);
    const leaf = leaves[0]!;
    const at = leaf.node.data.indexOf("看板");
    expect(context.selectionToAnchor(rangeOf(leaf, at, at + 5)).src_text).toBe("看板 😀");
  });

  it("padded and wrapped code spans", () => {
    const { root } = mappedSound(
      "a `` `b` `` and `  c  ` and ` `\n\n- wrapped `one\n  two` end\n- deeper `three\n   four`\n- `\n  five six `\n\n> `\n>seven `\n",
    );
    expect([...root.querySelectorAll("code")].map((el) => el.textContent)).toEqual([
      "`b`",
      " c ",
      " ",
      "one\ntwo",
      "three\n four",
      "five six",
      "seven",
    ]);
  });

  it("tables and tasks", () => {
    mappedSound("| a | b \\| c |\n|---|---|\n| `x \\| y` z | &lt;d&gt; 汉字 |\n\n- [ ] open\n  still\n- [x] done\n");
  });

  it("text that is verbatim, quote signs and indentation included", () => {
    mappedSound("<div>\n> > a\n    b\n  > c\n</div>\n\n```\n> > d\n\te\n```\n");
  });

  it("a span stored before the mapping was right marks what it says", () => {
    const { doc, leaves } = mappedSound("- first line of a bullet\n  second line is here\n  third line too\n");
    const context = new RenderContext(doc, leaves);
    const data = leaves[0]!.node.data;
    const at = data.indexOf("second line");
    expect(context.selectionToAnchor(rangeOf(leaves[0]!, at, at + 11))).toEqual({
      from: "L2-C3",
      to: "L2-C14",
      src_text: "second line",
    });
    expect(marked(context, "L2-C1", "L2-C12").trim()).toBe("second li");
  });
});

describe("a ticket's text", () => {
  it("renders as before: no ids, no front matter, no hidden source", () => {
    const { root } = renderDocument("---\nname: x\n---\n\n# Title\n\n<!-- c --> <a id=\"x\"></a>\n\n[a](a.md)\n", document);
    expect(root.querySelector("[id], .md-hidden, .md-front-matter, .md-page")).toBeNull();
    expect(root.querySelector("hr")).not.toBeNull();
    expect(root.querySelector("a")?.target).toBe("_blank");
  });

  it("hides HTML comments where asked to, and only those (TCK-e97g)", () => {
    const doc = "## Why\n\n<!-- say\nwhy -->\n\na <!-- b --> c\n\n<!-- d --> <b>e</b>\n\n<a id=\"x\"></a>\n\n`<!-- f -->`\n";
    const { root, leaves } = renderDocument(doc, document, { hideComments: true });
    expect([...root.querySelectorAll(".md-hidden")].map((el) => el.textContent)).toEqual(["<!-- say\nwhy -->", "<!-- b -->"]);
    expect([...root.querySelectorAll(".raw-html, .raw-inline")].map((el) => el.textContent)).toEqual([
      "<!-- d --> <b>e</b>",
      '<a id="x">',
      "</a>",
    ]);
    expect(root.querySelector("code")?.textContent).toBe("<!-- f -->");
    expect(root.querySelector("[id]")).toBeNull();
    // Every source character stays mapped.
    for (const leaf of leaves) expect(doc.slice(leaf.srcStart, leaf.srcEnd)).toBe(leaf.node.data);
  });
});
