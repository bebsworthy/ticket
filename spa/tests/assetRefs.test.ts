// TCK-xfx1: `referenceWithLabel` — byte parity with the Rust
// `asset_reference`, whose own test reads the same fixture.

import { describe, expect, it } from "vitest";
import { assetReference, referenceWithLabel } from "../src/lib/assetRefs.ts";
import type { AssetKind } from "../src/api/types.ts";
import fixture from "./fixtures/asset-refs.json";

const ROWS = fixture as Array<{ filename: string; caption: string | null; kind: AssetKind; reference: string }>;

describe("referenceWithLabel", () => {
  it.each(ROWS)("$reference", (row) => {
    expect(referenceWithLabel(row, row.caption ?? row.filename)).toBe(row.reference);
    expect(assetReference(row)).toBe(row.reference);
  });

  it("takes the chosen label over the caption, escaped; a blank one is the filename", () => {
    const row = { filename: "my notes.md", kind: "markdown" as const };
    expect(referenceWithLabel(row, "see [this]\\here")).toBe("[see \\[this\\]\\\\here](assets/my%20notes.md)");
    expect(referenceWithLabel(row, " \n ")).toBe("[my notes.md](assets/my%20notes.md)");
  });
});
