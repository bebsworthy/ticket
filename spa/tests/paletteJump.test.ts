// Palette id jumps (TCK-0094): which queries name a ticket id in the
// current project, canonicalized to the store's zero-padded `CODE-NNNN`.

import { describe, expect, it } from "vitest";
import { jumpIdFor } from "../src/lib/paletteJump.ts";

describe("jumpIdFor (TCK-0094)", () => {
  it("an exact id resolves, case-insensitively", () => {
    expect(jumpIdFor("KITE-0003", "KITE")).toBe("KITE-0003");
    expect(jumpIdFor("kite-0003", "KITE")).toBe("KITE-0003");
    expect(jumpIdFor("  KiTe-0003 ", "kite")).toBe("KITE-0003");
  });

  it("an unpadded or over-padded number part pads to four digits", () => {
    expect(jumpIdFor("kite-3", "KITE")).toBe("KITE-0003");
    expect(jumpIdFor("KITE-00003", "KITE")).toBe("KITE-0003");
    expect(jumpIdFor("KITE-12345", "KITE")).toBe("KITE-12345");
  });

  it("a bare number resolves in the current project", () => {
    expect(jumpIdFor("3", "KITE")).toBe("KITE-0003");
    expect(jumpIdFor("0003", "KITE")).toBe("KITE-0003");
    expect(jumpIdFor("42", "TCK")).toBe("TCK-0042");
  });

  it("another project's code never resolves here", () => {
    expect(jumpIdFor("BRL-0003", "KITE")).toBeNull();
  });

  it("zero and non-id text are not ids", () => {
    expect(jumpIdFor("0", "KITE")).toBeNull();
    expect(jumpIdFor("KITE-0000", "KITE")).toBeNull();
    expect(jumpIdFor("", "KITE")).toBeNull();
    expect(jumpIdFor("sync", "KITE")).toBeNull();
    expect(jumpIdFor("KITE-", "KITE")).toBeNull();
    expect(jumpIdFor("KITE 3", "KITE")).toBeNull();
    expect(jumpIdFor("3a", "KITE")).toBeNull();
    expect(jumpIdFor("-3", "KITE")).toBeNull();
  });
});
