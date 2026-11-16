// The Questions inbox keyboard reducer (TCK-0100, lib/inboxKeys.ts): the
// focus walk, Enter/o open, Esc drops the focus. TCK-paa6 moved choosing
// and deciding into the decision panel (tests/decisionKeys.test.ts).

import { describe, expect, it } from "vitest";
import { inboxKey } from "../src/lib/inboxKeys.ts";

const ROWS = ["q-1", "q-2", "q-3"];

describe("inboxKey", () => {
  it("j/k walk the focus, clamped; from nothing j lands first and k last", () => {
    expect(inboxKey("j", ROWS, null)).toEqual({ kind: "focus", id: "q-1" });
    expect(inboxKey("k", ROWS, null)).toEqual({ kind: "focus", id: "q-3" });
    expect(inboxKey("j", ROWS, "q-1")).toEqual({ kind: "focus", id: "q-2" });
    expect(inboxKey("k", ROWS, "q-2")).toEqual({ kind: "focus", id: "q-1" });
    expect(inboxKey("j", ROWS, "q-3")).toEqual({ kind: "none" });
    expect(inboxKey("k", ROWS, "q-1")).toEqual({ kind: "none" });
    expect(inboxKey("j", [], null)).toEqual({ kind: "none" });
  });

  it("Enter and o open the focused question; nothing without a focus", () => {
    expect(inboxKey("Enter", ROWS, "q-2")).toEqual({ kind: "open", id: "q-2" });
    expect(inboxKey("o", ROWS, "q-2")).toEqual({ kind: "open", id: "q-2" });
    expect(inboxKey("Enter", ROWS, null)).toEqual({ kind: "none" });
    expect(inboxKey("o", ROWS, "q-gone")).toEqual({ kind: "none" });
  });

  it("digits are the panel's now; Esc drops the focus", () => {
    expect(inboxKey("1", ROWS, "q-1")).toEqual({ kind: "none" });
    expect(inboxKey("Escape", ROWS, "q-1")).toEqual({ kind: "blur" });
    expect(inboxKey("Escape", ROWS, null)).toEqual({ kind: "none" });
  });
});
