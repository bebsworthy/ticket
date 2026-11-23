// lib/assetKind.ts (TCK-97s7): the one owner of the per-kind helpers.
// `isTextKind` / `embedsAsImage` are pinned to the Rust `AssetKind`
// (TCK-4wqq) by reading its source, so the twins cannot drift.

import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import {
  ASSET_KINDS,
  embedsAsImage,
  hasSourceView,
  humanSize,
  isTextKind,
  KIND_META,
  kindOf,
  kindShort,
} from "../src/lib/assetKind.ts";
import type { AssetKind } from "../src/api/types.ts";

const RUST = readFileSync(resolve(process.cwd(), "..", "crates", "ticket", "src", "model", "mod.rs"), "utf8");

/** The wire names a Rust `fn <name>(self) -> bool { matches!(…) }` lists. */
function rustKinds(fn: string): string[] {
  const body = new RegExp(`pub fn ${fn}\\(self\\) -> bool \\{([\\s\\S]*?)\\n    \\}`).exec(RUST)?.[1];
  expect(body, `AssetKind::${fn} not found`).toBeTruthy();
  return [...body!.matchAll(/AssetKind::(\w+)/g)].map((match) => match[1]!.toLowerCase()).sort();
}

describe("assetKind", () => {
  it("KIND_META covers all nine kinds with a label, a short and a glyph", () => {
    expect(ASSET_KINDS).toHaveLength(9);
    expect(Object.keys(KIND_META).sort()).toEqual([...ASSET_KINDS].sort());
    for (const kind of ASSET_KINDS) {
      const meta = KIND_META[kind];
      expect(meta.label.length, kind).toBeGreaterThan(0);
      expect(meta.short, kind).toMatch(/^[A-Z]{2,5}$/);
      expect(meta.glyph.length, kind).toBeGreaterThan(0);
    }
    expect(KIND_META.html.label).toBe("HTML");
    expect(KIND_META.markdown.label).toBe("Markdown");
    expect(KIND_META.markdown.short).toBe("MD");
    expect(KIND_META.mermaid.short).toBe("MMD");
    expect(KIND_META.text.short).toBe("TXT");
  });

  it("isTextKind matches the Rust AssetKind::is_text list", () => {
    expect(ASSET_KINDS.filter(isTextKind).sort()).toEqual(rustKinds("is_text"));
  });

  it("embedsAsImage matches AssetKind::embeds_as_image", () => {
    expect(ASSET_KINDS.filter(embedsAsImage).sort()).toEqual(rustKinds("embeds_as_image"));
  });

  it("kindOf reads the server's kind; kindShort shows other's extension", () => {
    const row = (kind: AssetKind, filename: string) => ({ kind, filename });
    expect(kindOf(row("svg", "x.png"))).toBe("svg");
    expect(kindShort(row("markdown", "notes.md"))).toBe("MD");
    expect(kindShort(row("other", "dump.bin"))).toBe("BIN");
    expect(kindShort(row("other", "archive.tar.gz"))).toBe("GZ");
    expect(kindShort(row("other", "Makefile"))).toBe("FILE");
    expect(kindShort(row("other", ".env"))).toBe("FILE");
    expect(kindShort(row("other", "x.verylongext"))).toBe("FILE");
  });

  it("the source toggle is for the rendered text kinds only", () => {
    expect(ASSET_KINDS.filter(hasSourceView)).toEqual(["svg", "html", "markdown", "mermaid"]);
  });

  it("humanSize", () => {
    expect(humanSize(12)).toBe("12 B");
    expect(humanSize(1234)).toBe("1.2 KiB");
    expect(humanSize(182 * 1024 + 300)).toBe("182 KiB");
    expect(humanSize(5 * 1024 * 1024)).toBe("5.0 MiB");
  });
});
