// TCK-paa6 — the decision panel's keys (lib/decisionKeys.ts).

import { describe, expect, it } from "vitest";
import { cardKey, choose, decisionKey, type DecisionKeyState } from "../src/lib/decisionKeys.ts";

const base: DecisionKeyState = {
  optionCount: 3,
  multiple: false,
  phase: "deciding",
  selection: [],
  box: null,
  focusOnCard: false,
  focusOnControl: false,
  typing: false,
  modifier: false,
  overlay: false,
  canClarify: true,
  live: true,
};

describe("decisionKey", () => {
  it("1–9 choose an existing option while deciding with no box open", () => {
    expect(decisionKey("2", base)).toEqual({ kind: "choose", n: 2 });
    expect(decisionKey("4", base)).toEqual({ kind: "none" }); // out of range
    expect(decisionKey("0", base)).toEqual({ kind: "none" });
    expect(decisionKey("1", { ...base, box: "note" })).toEqual({ kind: "none" });
    expect(decisionKey("1", { ...base, phase: "decided" })).toEqual({ kind: "none" });
    expect(decisionKey("1", { ...base, phase: "clarify" })).toEqual({ kind: "none" });
    expect(decisionKey("1", { ...base, live: false })).toEqual({ kind: "none" });
    // On a card the digits still choose (the card owns only Enter/Space/arrows).
    expect(decisionKey("1", { ...base, focusOnCard: true })).toEqual({ kind: "choose", n: 1 });
  });

  it("Enter decides only with a selection, no box, and focus off cards and controls", () => {
    expect(decisionKey("Enter", base)).toEqual({ kind: "none" });
    const chosen = { ...base, selection: [1] };
    expect(decisionKey("Enter", chosen)).toEqual({ kind: "decide" });
    expect(decisionKey("Enter", { ...chosen, focusOnCard: true })).toEqual({ kind: "none" });
    expect(decisionKey("Enter", { ...chosen, focusOnControl: true })).toEqual({ kind: "none" });
    expect(decisionKey("Enter", { ...chosen, box: "note" })).toEqual({ kind: "none" });
  });

  it("a opens the answer box, or the note box with a choice; c the clarify box when offered", () => {
    expect(decisionKey("a", base)).toEqual({ kind: "open", box: "answer" });
    expect(decisionKey("a", { ...base, selection: [2] })).toEqual({ kind: "open", box: "note" });
    expect(decisionKey("c", base)).toEqual({ kind: "open", box: "clarify" });
    expect(decisionKey("c", { ...base, canClarify: false })).toEqual({ kind: "none" }); // answered: refused
    expect(decisionKey("a", { ...base, phase: "decided" })).toEqual({ kind: "none" });
  });

  it("Esc closes an open box, otherwise it is the host's", () => {
    expect(decisionKey("Escape", { ...base, box: "clarify" })).toEqual({ kind: "close" });
    expect(decisionKey("Escape", base)).toEqual({ kind: "none" });
  });

  it("nothing fires while typing (but a box's Esc and ⌘/ctrl-Enter), with a modifier, or under an overlay", () => {
    const typing = { ...base, typing: true, selection: [1] };
    for (const key of ["1", "a", "c", "Enter"]) expect(decisionKey(key, typing), key).toEqual({ kind: "none" });
    expect(decisionKey("Escape", { ...typing, box: "note" })).toEqual({ kind: "close" });
    expect(decisionKey("Enter", { ...typing, box: "note", modifier: true })).toEqual({ kind: "send" });
    expect(decisionKey("Enter", { ...typing, box: "note" })).toEqual({ kind: "none" }); // a newline
    const modified = { ...base, modifier: true, selection: [1] };
    for (const key of ["1", "a", "c", "Enter"]) expect(decisionKey(key, modified), key).toEqual({ kind: "none" });
    const overlay = { ...base, overlay: true, selection: [1], box: "note" as const };
    for (const key of ["1", "a", "c", "Enter", "Escape"]) expect(decisionKey(key, overlay), key).toEqual({ kind: "none" });
  });
});

describe("choose", () => {
  it("replaces on single choice, toggles on multiple", () => {
    expect(choose([1], 2, false)).toEqual([2]);
    expect(choose([3], 1, true)).toEqual([1, 3]);
    expect(choose([1, 3], 3, true)).toEqual([1]);
  });
});

describe("cardKey", () => {
  const card = { n: 1, count: 3, multiple: false, modifier: false };
  it("Enter and Space select the card", () => {
    expect(cardKey("Enter", card)).toEqual({ kind: "select", n: 1 });
    expect(cardKey(" ", card)).toEqual({ kind: "select", n: 1 });
  });

  it("arrows move with wrap; single choice also selects, multiple only moves focus", () => {
    expect(cardKey("ArrowDown", card)).toEqual({ kind: "move", n: 2, select: true });
    expect(cardKey("ArrowRight", { ...card, n: 3 })).toEqual({ kind: "move", n: 1, select: true });
    expect(cardKey("ArrowUp", card)).toEqual({ kind: "move", n: 3, select: true });
    expect(cardKey("ArrowLeft", { ...card, n: 2, multiple: true })).toEqual({ kind: "move", n: 1, select: false });
  });

  it("ignores other keys and modified ones", () => {
    expect(cardKey("x", card)).toEqual({ kind: "none" });
    expect(cardKey("Enter", { ...card, modifier: true })).toEqual({ kind: "none" });
  });
});
