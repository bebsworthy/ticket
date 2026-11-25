// A markdown text as its source, for a document that cannot be rendered
// (TCK-qg4r): the renderer's result with one tracked leaf per line.

import { alignLeaf, canonicalizeDocument, type RenderedLeaf } from "./anchor.ts";
import type { RenderResult } from "./render.ts";

export function renderSource(rawMarkdown: string, dom: Document): RenderResult {
  const doc = canonicalizeDocument(rawMarkdown);
  const root = dom.createElement("div");
  root.className = "md-source";
  const leaves: RenderedLeaf[] = [];
  let at = 0;
  for (const line of doc === "" ? [] : doc.slice(0, -1).split("\n")) {
    const block = dom.createElement("div");
    if (line !== "") {
      const node = dom.createTextNode(line);
      const srcEnd = at + line.length;
      leaves.push({ node, srcStart: at, srcEnd, align: alignLeaf(doc, at, srcEnd, line, false), block });
      block.append(node);
    }
    root.append(block);
    at += line.length + 1;
  }
  return { root, doc, leaves, warnings: [] };
}
