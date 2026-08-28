// The board's multi-selection state machine (TCK-0058) — the pure lib
// behind x / shift-j·k / modifier-click. toggle is immutable, rangeTo
// slices the FLAT render order (column and group boundaries alike — the
// walk is one list), prune drops ids the board no longer renders.

import { describe, expect, it } from "vitest";
import { prune, rangeTo, toggle } from "../src/lib/boardSelection.ts";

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
