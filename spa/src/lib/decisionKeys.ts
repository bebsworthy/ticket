// The decision panel's keys (TCK-paa6) — pure reducers, so the whole
// contract is unit-tested outside the component:
//
//   1 … 9      choose option N (toggle on multiple, replace on single),
//              while deciding and no box is open
//   Enter      decide, with a selection, no box open, and focus off the
//              cards and off every button or link
//   a          the answer box, or the note box when something is chosen
//   c          the clarify box (open questions only)
//   Escape     close the open box; otherwise "none" (the host owns Esc:
//              drawer, panel close, back)
//
// Inside a box's textarea only Esc (close) and ⌘/ctrl-Enter (send) act.
// None of the rest fire while typing, with a modifier, or under the help
// sheet or the palette. Host keys (j/k, o, u) are not here.
//
// On a card (`cardKey`, the card's own handler): Enter and Space select
// it; the arrows move focus, wrapping, and on single choice also select,
// like a native radio group.

import type { Phase } from "./decisionModel.ts";

export type DecisionBox = "answer" | "note" | "clarify";

export interface DecisionKeyState {
  optionCount: number;
  multiple: boolean;
  phase: Phase;
  /** Chosen options, 1-based. */
  selection: number[];
  box: DecisionBox | null;
  /** Focus sits on an option card. */
  focusOnCard: boolean;
  /** Focus sits on a button or link (it owns its own Enter). */
  focusOnControl: boolean;
  /** Focus sits in a text field. */
  typing: boolean;
  /** ⌘, ctrl or alt is held. */
  modifier: boolean;
  /** The help sheet or the palette is open. */
  overlay: boolean;
  /** Clarify is offered (an open question with the clarify write). */
  canClarify: boolean;
  /** The panel can write at all (not read-only). */
  live: boolean;
}

export type DecisionKeyAction =
  | { kind: "none" }
  | { kind: "choose"; n: number }
  | { kind: "decide" }
  | { kind: "open"; box: DecisionBox }
  | { kind: "close" }
  | { kind: "send" };

const NONE: DecisionKeyAction = { kind: "none" };

export function decisionKey(key: string, state: DecisionKeyState): DecisionKeyAction {
  if (state.overlay) return NONE;
  if (state.typing) {
    if (state.box === null) return NONE;
    if (key === "Escape") return { kind: "close" };
    if (key === "Enter" && state.modifier) return { kind: "send" };
    return NONE;
  }
  if (key === "Escape") return state.box !== null ? { kind: "close" } : NONE;
  if (state.modifier || !state.live || state.phase !== "deciding") return NONE;
  if (/^[1-9]$/.test(key)) {
    const n = Number(key);
    if (state.box !== null || n > state.optionCount) return NONE;
    return { kind: "choose", n };
  }
  switch (key) {
    case "Enter":
      if (state.selection.length === 0 || state.box !== null || state.focusOnCard || state.focusOnControl) return NONE;
      return { kind: "decide" };
    case "a":
      return { kind: "open", box: state.selection.length > 0 ? "note" : "answer" };
    case "c":
      return state.canClarify ? { kind: "open", box: "clarify" } : NONE;
    default:
      return NONE;
  }
}

/** The selection after choosing option `n` (1-based). */
export function choose(selection: number[], n: number, multiple: boolean): number[] {
  if (!multiple) return [n];
  return selection.includes(n) ? selection.filter((m) => m !== n) : [...selection, n].sort((a, b) => a - b);
}

export type CardKeyAction =
  | { kind: "none" }
  | { kind: "select"; n: number }
  | { kind: "move"; n: number; select: boolean };

/** A key on option card `n` (1-based) of `count`. */
export function cardKey(
  key: string,
  card: { n: number; count: number; multiple: boolean; modifier: boolean },
): CardKeyAction {
  if (card.modifier) return { kind: "none" };
  switch (key) {
    case "Enter":
    case " ":
      return { kind: "select", n: card.n };
    case "ArrowDown":
    case "ArrowRight":
      return { kind: "move", n: (card.n % card.count) + 1, select: !card.multiple };
    case "ArrowUp":
    case "ArrowLeft":
      return { kind: "move", n: ((card.n + card.count - 2) % card.count) + 1, select: !card.multiple };
    default:
      return { kind: "none" };
  }
}
