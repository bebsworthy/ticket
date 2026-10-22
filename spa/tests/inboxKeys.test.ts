// The Questions inbox keyboard reducer (TCK-0100, lib/inboxKeys.ts): the
// whole j/k · 1–9 · Enter · o · Esc contract as a pure table — the
// component tests (questions.test.ts) and e2e only prove the wiring.

import { describe, expect, it } from "vitest";
import { inboxKey, type InboxKeyRow } from "../src/lib/inboxKeys.ts";

const ROWS: InboxKeyRow[] = [
  { id: "q-1", approvable: [0, 1] },
  { id: "q-2", approvable: [1] }, // suggestion 0 already approved
  { id: "q-3", approvable: [] }, // free-form question
];
const at = (focus: string | null, pick: number | null = null) => ({ focus, pick });

describe("inboxKey", () => {
  it("j/k move the focus, clamped; from nothing j is the first row and k the last", () => {
    expect(inboxKey("j", ROWS, at(null))).toEqual({ kind: "focus", id: "q-1" });
    expect(inboxKey("k", ROWS, at(null))).toEqual({ kind: "focus", id: "q-3" });
    expect(inboxKey("j", ROWS, at("q-1"))).toEqual({ kind: "focus", id: "q-2" });
    expect(inboxKey("k", ROWS, at("q-2"))).toEqual({ kind: "focus", id: "q-1" });
    expect(inboxKey("j", ROWS, at("q-3"))).toEqual({ kind: "none" });
    expect(inboxKey("k", ROWS, at("q-1"))).toEqual({ kind: "none" });
    expect(inboxKey("j", [], at(null))).toEqual({ kind: "none" });
    // A focus that left the view restarts from the edge.
    expect(inboxKey("j", ROWS, at("q-gone"))).toEqual({ kind: "focus", id: "q-1" });
  });

  it("digits PICK an approvable suggestion of the focused row — never commit", () => {
    expect(inboxKey("1", ROWS, at("q-1"))).toEqual({ kind: "pick", id: "q-1", index: 0 });
    expect(inboxKey("2", ROWS, at("q-1"))).toEqual({ kind: "pick", id: "q-1", index: 1 });
    // Already-approved, out of range, free-form, or no focus: nothing.
    expect(inboxKey("1", ROWS, at("q-2"))).toEqual({ kind: "none" });
    expect(inboxKey("3", ROWS, at("q-1"))).toEqual({ kind: "none" });
    expect(inboxKey("1", ROWS, at("q-3"))).toEqual({ kind: "none" });
    expect(inboxKey("1", ROWS, at(null))).toEqual({ kind: "none" });
    expect(inboxKey("0", ROWS, at("q-1"))).toEqual({ kind: "none" });
  });

  it("Enter approves a live pick, else opens the ticket; o always opens", () => {
    expect(inboxKey("Enter", ROWS, at("q-1", 1))).toEqual({ kind: "approve", id: "q-1", index: 1 });
    expect(inboxKey("Enter", ROWS, at("q-1"))).toEqual({ kind: "open", id: "q-1" });
    // A stale pick (no longer approvable) degrades to open, never approves.
    expect(inboxKey("Enter", ROWS, at("q-2", 0))).toEqual({ kind: "open", id: "q-2" });
    expect(inboxKey("Enter", ROWS, at(null))).toEqual({ kind: "none" });
    expect(inboxKey("o", ROWS, at("q-3"))).toEqual({ kind: "open", id: "q-3" });
    expect(inboxKey("o", ROWS, at("q-1", 0))).toEqual({ kind: "open", id: "q-1" });
    expect(inboxKey("o", ROWS, at(null))).toEqual({ kind: "none" });
  });

  it("Escape unwinds: the pick first, then the focus", () => {
    expect(inboxKey("Escape", ROWS, at("q-1", 0))).toEqual({ kind: "unpick" });
    expect(inboxKey("Escape", ROWS, at("q-1"))).toEqual({ kind: "blur" });
    expect(inboxKey("Escape", ROWS, at(null))).toEqual({ kind: "none" });
  });

  it("other keys do nothing", () => {
    expect(inboxKey("x", ROWS, at("q-1"))).toEqual({ kind: "none" });
    expect(inboxKey("J", ROWS, at("q-1"))).toEqual({ kind: "none" });
  });
});
