// Why a ticket cannot start (TCK-p3gf), from the reasons the server sends
// with a row or a ticket (SPEC §4.4 *Readiness*). Nothing here decides
// readiness; it only puts the reasons into words.
import type { NotReadyReason, Readiness } from "../api/types.ts";

type Blocked = Extract<NotReadyReason, { kind: "blocked" }>;
type Asked = Extract<NotReadyReason, { kind: "question" }>;

export const blockersOf = (ticket: Readiness): Blocked[] =>
  (ticket.not_ready ?? []).filter((reason) => reason.kind === "blocked");

export const blockingQuestionsOf = (ticket: Readiness): Asked[] =>
  (ticket.not_ready ?? []).filter((reason) => reason.kind === "question");

/** `<ID> · <title> (via <P>)`. */
export function blockerText(blocker: Blocked): string {
  const named = blocker.title ? `${blocker.blocker} · ${blocker.title}` : blocker.blocker;
  return blocker.via ? `${named} (via ${blocker.via})` : named;
}

/** `blocked by <ID> · <title>; …`, or null when nothing blocks it. */
export function blockedText(blockers: Blocked[]): string | null {
  return blockers.length > 0 ? `blocked by ${blockers.map(blockerText).join("; ")}` : null;
}

/** Whose answer a blocking question waits for: the agent's when every one
 * of them was handed back for clarification. Null without any. */
export function waitingOn(questions: Asked[]): "you" | "agent" | null {
  if (questions.length === 0) return null;
  return questions.every((question) => question.clarify === true) ? "agent" : "you";
}

/** The questions, one to a line. */
export function questionsText(questions: Asked[]): string {
  return questions
    .map((question) => (question.text ? `${question.question} · ${question.text}` : question.question))
    .join("\n");
}
