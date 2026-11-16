// TCK-hg07: a failed lazy `import("mermaid")` (a stale cached `/` naming
// chunks a rebuild deleted — docs/build.md "Known caching seam") leaves
// the fence's source visible and surfaces the reload warning.

import { describe, expect, it, vi } from "vitest";
import { renderDocument } from "../src/lib/markdown/render.ts";
import { hydrateDiagrams, LOAD_FAILED } from "../src/lib/markdown/mermaid.ts";

vi.mock("mermaid", () => {
  throw new Error("Failed to fetch dynamically imported module");
});

describe("hydrateDiagrams when the renderer chunk cannot load", () => {
  it("keeps the source and warns to reload", async () => {
    const { root } = renderDocument("```mermaid\ngraph TD\n  A-->B\n```", document);
    const warnings = await hydrateDiagrams(root, { scheme: "light" });
    expect(warnings).toEqual([LOAD_FAILED]);
    expect(root.querySelector("figure")).toBeNull();
    expect(root.querySelector("pre")?.classList.contains("md-diagram-source")).toBe(false);
  });
});
