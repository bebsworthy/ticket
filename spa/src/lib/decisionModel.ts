// The decision panel's selection and write plan (TCK-paa6) — pure.
//
// A decision is a Snapshot: the approved options (1-based) and the free
// answer text. Decide turns the panel's selection (plus an optional note,
// or an own-words answer) into a target Snapshot, and `planWrites` gives
// the minimal ordered writes from what the server holds to that target,
// approvals first. Undo is the same planner the other way:
// `planWrites(after, before)`. There is no batch route, so a multiple
// choice Decide is several writes; `runPlan` stops at the first failure.

import { ConflictError } from "../api/envelope.ts";
import type { QuestionView } from "../api/types.ts";
import type { DisplayQuestion } from "./questionLegacy.ts";

export interface Snapshot {
  /** Approved options, 1-based, ascending. */
  approved: number[];
  answer: string | null;
}

/** The decision the panel asks for: same shape as what the server holds. */
export type Target = Snapshot;

export type Write =
  | { kind: "approve"; n: number }
  | { kind: "unapprove"; n?: number }
  | { kind: "answer"; text: string }
  | { kind: "unanswer" };

/** The writes a decision surface can make. Each resolves when the write
 * landed (with the server's view when it has one) and rejects with the
 * house envelope error. */
export interface DecisionActions {
  approve(n: number): Promise<QuestionView | unknown>;
  /** One approval (1-based), or every approval without `n`. */
  unapprove(n?: number): Promise<QuestionView | unknown>;
  answer(text: string): Promise<QuestionView | unknown>;
  unanswer(): Promise<QuestionView | unknown>;
  clarify(note: string): Promise<QuestionView | unknown>;
  unclarify(): Promise<QuestionView | unknown>;
}

/** What `ondecided` reports: the decision that just landed, with the
 * snapshots undo needs. `label` names it for the toast. */
export interface DecisionRecord {
  /** The question's project (TCK-st5d): an undo may run from another one. */
  project: string;
  qid: string;
  ticket: string;
  kind: "decide" | "answer" | "clarify";
  multiple: boolean;
  before: Snapshot;
  after: Snapshot;
  label: string;
}

export type Phase = "resolved" | "clarify" | "decided" | "deciding";

export function snapshotOf(view: Pick<QuestionView, "suggestions" | "answer">): Snapshot {
  return {
    approved: view.suggestions.flatMap((suggestion, index) => (suggestion.approved ? [index + 1] : [])),
    answer: view.answer?.text ?? null,
  };
}

/** The panel's phase: resolved; clarify (open, handed back); decided
 * (answered, not changing); deciding (open, or answered while changing). */
export function phaseOf(view: Pick<QuestionView, "status" | "clarify">, changing: boolean): Phase {
  if (view.status === "resolved") return "resolved";
  if (view.status === "open") return view.clarify ? "clarify" : "deciding";
  return changing ? "deciding" : "decided";
}

const textOf = (answer: string | null): string | null => (answer !== null && answer.trim().length > 0 ? answer : null);

/** The minimal ordered writes from `before` to `target`: approvals first
 * (single choice: one approve, which replaces, or unapprove-all; multiple:
 * approve each new option ascending, then unapprove each dropped one),
 * then the answer (overwrite when it differs, clear when the target has
 * none). */
export function planWrites(before: Snapshot, target: Target, multiple: boolean): Write[] {
  const writes: Write[] = [];
  const had = [...before.approved].sort((a, b) => a - b);
  const want = [...new Set(target.approved)].sort((a, b) => a - b);
  if (multiple) {
    for (const n of want) if (!had.includes(n)) writes.push({ kind: "approve", n });
    for (const n of had) if (!want.includes(n)) writes.push({ kind: "unapprove", n });
  } else if (want.length > 0) {
    const n = want[0]!;
    if (had.length !== 1 || had[0] !== n) writes.push({ kind: "approve", n });
  } else if (had.length > 0) {
    writes.push({ kind: "unapprove" });
  }
  const answer = textOf(target.answer);
  if (answer !== null) {
    if (answer !== before.answer) writes.push({ kind: "answer", text: answer });
  } else if (before.answer !== null) {
    writes.push({ kind: "unanswer" });
  }
  return writes;
}

/** Run `plan` in order, stopping at the first failure. A ConflictError
 * committed (drift left) and counts as landed. `last` is the last view a
 * write returned. */
export async function runPlan(
  plan: Write[],
  actions: Pick<DecisionActions, "approve" | "unapprove" | "answer" | "unanswer">,
): Promise<{ done: number; error?: Error; last?: QuestionView }> {
  let done = 0;
  let last: QuestionView | undefined;
  for (const write of plan) {
    try {
      const result =
        write.kind === "approve"
          ? await actions.approve(write.n)
          : write.kind === "unapprove"
            ? await actions.unapprove(write.n)
            : write.kind === "answer"
              ? await actions.answer(write.text)
              : await actions.unanswer();
      if (isView(result)) last = result;
    } catch (cause) {
      if (!(cause instanceof ConflictError)) {
        return { done, error: cause instanceof Error ? cause : new Error(String(cause)), last };
      }
    }
    done++;
  }
  return { done, last };
}

function isView(value: unknown): value is QuestionView {
  return typeof value === "object" && value !== null && "id" in value && "suggestions" in value && "status" in value;
}

/** Markdown-light plain text for a label (code ticks and emphasis marks
 * dropped). */
export function plainInline(text: string): string {
  return text.replace(/`([^`]*)`/g, "$1").replace(/(\*\*|__|\*|_)(\S(?:.*?\S)?)\1/g, "$2");
}

/** The option titles of `approved` (1-based), joined " + ". */
export function choiceLabel(display: DisplayQuestion, approved: number[]): string {
  return approved.map((n) => plainInline(display.options[n - 1]?.title ?? `option ${n}`)).join(" + ");
}

/** The primary button's text. */
export function decideLabel(display: DisplayQuestion, selection: number[], multiple: boolean): string {
  if (selection.length === 0) return multiple ? "Choose one or more" : "Choose an option";
  if (multiple) return `Decide: ${selection.length} chosen`;
  return `Decide: ${choiceLabel(display, selection.slice(0, 1))}`;
}
