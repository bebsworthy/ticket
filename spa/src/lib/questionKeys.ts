// The question page's keyboard model (TCK-7v8m) — a pure reducer, the
// page twin of lib/inboxKeys.ts:
//
//   j / →      next question in the walk (clamped)
//   k / ←      previous question (clamped)
//   1 … 9      PICK option N (q-ed20vt9): the page scrolls to it and
//              focuses its button; nothing is sent
//   Enter      approve the pick — on a multiple-choice question, Enter on
//              an already-approved pick removes it (the page never
//              advances on a multiple question: j or "Done → next" does)
//   o          open the ticket
//   Escape     drop the pick, then back to the inbox
//
// A single-choice question's approved option is not pickable (its button
// is Undo, a different act); a read-only question (resolved) picks nothing.

export interface QuestionKeyState {
  /** The options' approval marks, in order. */
  options: ReadonlyArray<{ approved: boolean }>;
  multiple: boolean;
  /** False when the question takes no decision here (resolved, deleted). */
  actionable: boolean;
  /** The picked option (0-based), or null. */
  pick: number | null;
  hasPrev: boolean;
  hasNext: boolean;
}

export type QuestionKeyAction =
  | { kind: "none" }
  | { kind: "prev" }
  | { kind: "next" }
  | { kind: "pick"; index: number }
  | { kind: "approve"; index: number }
  | { kind: "unapprove"; index: number }
  | { kind: "open" }
  | { kind: "unpick" }
  | { kind: "back" };

/** What `key` does on the question page in `state`. */
export function questionKey(key: string, state: QuestionKeyState): QuestionKeyAction {
  switch (key) {
    case "j":
    case "ArrowRight":
      return state.hasNext ? { kind: "next" } : { kind: "none" };
    case "k":
    case "ArrowLeft":
      return state.hasPrev ? { kind: "prev" } : { kind: "none" };
    case "o":
      return { kind: "open" };
    case "Escape":
      return state.pick !== null ? { kind: "unpick" } : { kind: "back" };
    case "Enter": {
      if (!state.actionable || state.pick === null) return { kind: "none" };
      const option = state.options[state.pick];
      if (option === undefined) return { kind: "none" };
      if (!option.approved) return { kind: "approve", index: state.pick };
      return state.multiple ? { kind: "unapprove", index: state.pick } : { kind: "none" };
    }
    default: {
      if (!/^[1-9]$/.test(key) || !state.actionable) return { kind: "none" };
      const index = Number(key) - 1;
      const option = state.options[index];
      if (option === undefined || (option.approved && !state.multiple)) return { kind: "none" };
      return { kind: "pick", index };
    }
  }
}
