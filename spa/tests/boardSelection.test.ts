// The board's multi-selection state machine (TCK-0058) — the pure lib
// behind x / shift-j·k / modifier-click. toggle is immutable, rangeTo
// slices the FLAT render order (column and group boundaries alike — the
// walk is one list), prune drops ids the board no longer renders.

import { describe, expect, it } from "vitest";
import { columnStep, prune, rangeTo, toggle } from "../src/lib/boardSelection.ts";

describe("toggle", () => {
  it("adds an absent id without touching the input set (immutable)", () => {
    const ids = new Set(["a"]);
    const next = toggle(ids, "b");
    expect([...next].sort()).toEqual(["a", "b"]);
    expect(ids.has("b")).toBe(false);
  });

  it("removes a present id, leaving the rest", () => {
    expect([...toggle(new Set(["a", "b"]), "a")]).toEqual(["b"]);
  });
});

describe("rangeTo", () => {
  // The flat orderedIds walk: column boundaries (todo|doing) and group
  // boundaries (inside a column) are both just positions in this list.
  const ordered = ["a", "b", "c", "d", "e"];

  it("slices forward, inclusive, across column boundaries of the flat list", () => {
    expect([...rangeTo(ordered, "a", "c")]).toEqual(["a", "b", "c"]);
    expect([...rangeTo(ordered, "c", "e")]).toEqual(["c", "d", "e"]);
  });

  it("slices backward: the set is the same span, in walk order", () => {
    expect([...rangeTo(ordered, "d", "b")]).toEqual(["b", "c", "d"]);
  });

  it("a single-card run is just the anchor/cursor card", () => {
    expect([...rangeTo(ordered, "c", "c")]).toEqual(["c"]);
  });

  it("a null or stale anchor degenerates to just the cursor", () => {
    expect([...rangeTo(ordered, null, "c")]).toEqual(["c"]);
    expect([...rangeTo(ordered, "zz", "c")]).toEqual(["c"]);
  });

  it("a stale cursor (not rendered) yields an empty set", () => {
    expect(rangeTo(ordered, "a", "zz").size).toBe(0);
  });
});

describe("prune", () => {
  it("drops ids absent from the live render, keeps the rest in order", () => {
    expect([...prune(new Set(["a", "c", "x"]), ["a", "b", "c"])]).toEqual(["a", "c"]);
  });

  it("an empty selection stays empty; a fully-hidden selection empties", () => {
    expect(prune(new Set(), ["a"]).size).toBe(0);
    expect(prune(new Set(["a"]), []).size).toBe(0);
  });

  it("never mutates its input", () => {
    const ids = new Set(["a", "x"]);
    prune(ids, ["a"]);
    expect([...ids].sort()).toEqual(["a", "x"]);
  });
});

describe("columnStep (TCK-0098 h/l)", () => {
  const columns = [["a1", "a2", "a3"], [], ["c1"], ["d1", "d2"]];

  it("no cursor: l seats on the first non-empty column, h on the last", () => {
    expect(columnStep(columns, null, 1)).toBe("a1");
    expect(columnStep(columns, null, -1)).toBe("d1");
    expect(columnStep(columns, "gone", 1)).toBe("a1"); // a stale cursor seats afresh
  });

  it("steps over empty columns, keeping the row (clamped to the target)", () => {
    expect(columnStep(columns, "a1", 1)).toBe("c1"); // the empty column is skipped
    expect(columnStep(columns, "a3", 1)).toBe("c1"); // row 2 clamps to the only card
    expect(columnStep(columns, "c1", 1)).toBe("d1");
    expect(columnStep(columns, "d2", -1)).toBe("c1");
    expect(columnStep([["a1", "a2"], ["b1", "b2"]], "a2", 1)).toBe("b2"); // same row
  });

  it("the edges stay put; nothing rendered is null", () => {
    expect(columnStep(columns, "d2", 1)).toBe("d2");
    expect(columnStep(columns, "a2", -1)).toBe("a2");
    expect(columnStep([[], []], null, 1)).toBeNull();
  });
});
