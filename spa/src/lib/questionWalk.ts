// The question walk (TCK-7v8m) — pure, so the order, the "N of M open"
// position and the advance-after-a-decision rule are unit-tested outside
// the page.
//
// - `inboxOrder`: blocking questions first, then the server's own order
//   (oldest first) — the inbox's Open view uses the SAME sort, so the
//   page's numbers match the list the human just left (q-khxrprx).
// - `walk`: the questions waiting on the human — open, not flagged for
//   clarification (a flagged one waits on the agent).
// - `walkPosition`: where a question sits — `N of M` inside the walk, or
//   its state (answered / waiting on agent / resolved) outside it, with the
//   nearest walk members by inbox order as prev/next.
// - `advanceTarget`: after a decision, the next walk member after the
//   current one in the PRE-action snapshot, else the first remaining,
//   else null ("All caught up").

import type { QuestionView } from "../api/types.ts";

type WalkRow = Pick<QuestionView, "id" | "status" | "clarify" | "blocking">;

/** Blocking first, then the input (server, oldest-first) order — stable. */
export function inboxOrder<T extends WalkRow>(rows: readonly T[]): T[] {
  return rows
    .map((row, index) => ({ row, index }))
    .sort((a, b) => Number(b.row.blocking === true) - Number(a.row.blocking === true) || a.index - b.index)
    .map(({ row }) => row);
}

/** Is this question waiting on the human (open, not handed back)? */
export function inWalk(row: WalkRow): boolean {
  return row.status === "open" && (row.clarify ?? null) === null;
}

/** The walk: the questions waiting on the human, in inbox order. */
export function walk<T extends WalkRow>(rows: readonly T[]): T[] {
  return inboxOrder(rows).filter(inWalk);
}

export type WalkState = "walk" | "answered" | "waiting" | "resolved";

export interface WalkPosition {
  /** 1-based place in the walk; null outside it. */
  n: number | null;
  /** The walk's length — the M of "N of M open". */
  m: number;
  state: WalkState;
  prev: string | null;
  next: string | null;
}

/** Where `qid` sits. `row` is the question itself when known (a resolved
 * one is not among `rows`, which hold only open + answered questions). */
export function walkPosition(rows: readonly WalkRow[], qid: string, row?: WalkRow): WalkPosition {
  const ordered = inboxOrder(rows);
  const members = ordered.filter(inWalk);
  const self = row ?? ordered.find((candidate) => candidate.id === qid);
  const state: WalkState =
    self === undefined || self.status === "resolved"
      ? "resolved"
      : inWalk(self)
        ? "walk"
        : self.status === "open"
          ? "waiting"
          : "answered";
  const at = members.findIndex((member) => member.id === qid);
  if (at !== -1) {
    return {
      n: at + 1,
      m: members.length,
      state,
      prev: at > 0 ? members[at - 1]!.id : null,
      next: at < members.length - 1 ? members[at + 1]!.id : null,
    };
  }
  // Outside the walk: the nearest members around its place in inbox
  // order (a question not in the list at all has no place — next is the
  // first member).
  const place = ordered.findIndex((candidate) => candidate.id === qid);
  const before = place === -1 ? [] : ordered.slice(0, place).filter(inWalk);
  const after = place === -1 ? members : ordered.slice(place + 1).filter(inWalk);
  return {
    n: null,
    m: members.length,
    state,
    prev: before.length > 0 ? before[before.length - 1]!.id : null,
    next: after[0]?.id ?? null,
  };
}

/** Where to go after a decision on `current`: the first id after it in
 * `snapshot` (the inbox order taken BEFORE the action) that is still in
 * `live` (the walk now), else the first live one from the top, else null.
 * `current` itself never qualifies — its decision just took it out. */
export function advanceTarget(
  snapshot: readonly string[],
  current: string,
  live: ReadonlySet<string> | readonly string[],
): string | null {
  const alive = live instanceof Set ? live : new Set(live as readonly string[]);
  const ok = (id: string) => id !== current && alive.has(id);
  const at = snapshot.indexOf(current);
  return snapshot.slice(at + 1).find(ok) ?? snapshot.find(ok) ?? null;
}
