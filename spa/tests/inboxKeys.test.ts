// The question hosts' key reducers (lib/inboxKeys.ts). TCK-t8a2: the
// inbox's j/k select the row the one panel shows (clamped), o opens its
// ticket, and nothing else is the inbox's (the panel owns 1–9, Enter, a,
// c and a box's Esc — tests/decisionKeys.test.ts; `u` is the route's).
// `pageKey` is the question page's walk, o, u and Esc.

import { describe, expect, it } from "vitest";
import { inboxKey, pageKey } from "../src/lib/inboxKeys.ts";

const ROWS = ["q-1", "q-2", "q-3"];

describe("inboxKey", () => {
  it("j/k select the next / previous row, clamped; from nothing j lands first and k last", () => {
    expect(inboxKey("j", ROWS, null)).toEqual({ kind: "select", id: "q-1" });
    expect(inboxKey("k", ROWS, null)).toEqual({ kind: "select", id: "q-3" });
    expect(inboxKey("j", ROWS, "q-1")).toEqual({ kind: "select", id: "q-2" });
    expect(inboxKey("k", ROWS, "q-2")).toEqual({ kind: "select", id: "q-1" });
    expect(inboxKey("j", ROWS, "q-3")).toEqual({ kind: "none" });
    expect(inboxKey("k", ROWS, "q-1")).toEqual({ kind: "none" });
    expect(inboxKey("j", [], null)).toEqual({ kind: "none" });
    // A selection outside the visible rows (answered elsewhere) counts as none.
    expect(inboxKey("j", ROWS, "q-gone")).toEqual({ kind: "select", id: "q-1" });
  });

  it("o opens the selected question's ticket", () => {
    expect(inboxKey("o", ROWS, "q-2")).toEqual({ kind: "open", id: "q-2" });
    expect(inboxKey("o", ROWS, null)).toEqual({ kind: "none" });
  });

  it("nothing else is the inbox's: Enter, Esc, digits, a, c and u", () => {
    for (const key of ["Enter", "Escape", "1", "9", "a", "c", "u", "x"]) {
      expect(inboxKey(key, ROWS, "q-1"), key).toEqual({ kind: "none" });
    }
  });
});

describe("pageKey", () => {
  const state = { prev: "q-1", next: "q-3", live: true, loaded: true, canUndo: false };

  it("j/→ and k/← walk while live; nothing past the ends", () => {
    expect(pageKey("j", state)).toEqual({ kind: "go", id: "q-3" });
    expect(pageKey("ArrowRight", state)).toEqual({ kind: "go", id: "q-3" });
    expect(pageKey("k", state)).toEqual({ kind: "go", id: "q-1" });
    expect(pageKey("ArrowLeft", state)).toEqual({ kind: "go", id: "q-1" });
    expect(pageKey("j", { ...state, next: null })).toEqual({ kind: "none" });
    expect(pageKey("k", { ...state, live: false })).toEqual({ kind: "none" });
  });

  it("o opens a loaded question's ticket; u undoes a standing offer; Esc goes back", () => {
    expect(pageKey("o", state)).toEqual({ kind: "open" });
    expect(pageKey("o", { ...state, loaded: false })).toEqual({ kind: "none" });
    expect(pageKey("u", state)).toEqual({ kind: "none" });
    expect(pageKey("u", { ...state, canUndo: true })).toEqual({ kind: "undo" });
    expect(pageKey("Escape", state)).toEqual({ kind: "back" });
    expect(pageKey("Enter", state)).toEqual({ kind: "none" });
  });
});
