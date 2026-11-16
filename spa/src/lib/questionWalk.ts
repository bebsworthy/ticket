// The question walk (TCK-7v8m, TCK-t8a2) — pure, so the tabs, the triage
// order, the "N of M" position and the advance-after-a-decision rule are
// unit-tested outside the routes.
//
// - `inboxOrder`: blocking questions first, then the server's own order
//   (oldest first) — q-khxrprx.
// - `toDecide` / `waitingOnAgent` / `onClosedTicket`: the inbox's two tabs
//   (To decide: open, not flagged for clarification; Waiting on agent:
//   answered, or flagged) and its closed-ticket chip.
// - `triageGroups` / `triageOrder`: the inbox list — grouped by ticket,
//   `inboxOrder` inside each group, groups ordered by their first row's
//   place in `inboxOrder` (a ticket holding a blocking question leads).
//   `triageOrder` is THE order: the list, `j`/`k`, `N of M` and advance.
// - `walk` / `walkPosition`: the questions waiting on the human in triage
//   order, and where a question sits — `N of M` inside the walk, or its
//   state (answered / waiting on agent / resolved) outside it, with the
//   nearest walk members as prev/next.
// - `advanceTarget`: after a decision, the next walk member after the
//   current one in the PRE-action snapshot, else the first remaining,
//   else null ("Nothing to decide").

import type { QuestionView } from "../api/types.ts";

type WalkRow = Pick<QuestionView, "id" | "status" | "clarify" | "blocking"> & {
  /** The owning ticket (inbox rows); rows without one form one group. */
  ticket?: string;
  ticket_status?: string;
};

/** Blocking first, then the input (server, oldest-first) order — stable. */
export function inboxOrder<T extends WalkRow>(rows: readonly T[]): T[] {
  return rows
    .map((row, index) => ({ row, index }))
    .sort((a, b) => Number(b.row.blocking === true) - Number(a.row.blocking === true) || a.index - b.index)
    .map(({ row }) => row);
}

/** The To decide tab: open and not handed back to the agent. */
export function toDecide(row: WalkRow): boolean {
  return row.status === "open" && (row.clarify ?? null) === null;
}

/** The older name of {@link toDecide} (the walk's membership). */
export const inWalk = toDecide;

/** The Waiting on agent tab: answered, or open with a clarify request. */
export function waitingOnAgent(row: WalkRow): boolean {
  return row.status === "answered" || (row.status === "open" && (row.clarify ?? null) !== null);
}

/** The closed-ticket chip: the owning ticket is done or canceled. */
export function onClosedTicket(row: Pick<WalkRow, "ticket_status">): boolean {
  return row.ticket_status === "done" || row.ticket_status === "canceled";
}

export interface TriageGroup<T> {
  ticket: string;
  rows: T[];
}

/** The inbox list's groups: one per ticket, `inboxOrder` inside, groups
 * by their first row's place in `inboxOrder`. */
export function triageGroups<T extends WalkRow>(rows: readonly T[]): TriageGroup<T>[] {
  const groups = new Map<string, TriageGroup<T>>();
  for (const row of inboxOrder(rows)) {
    const ticket = row.ticket ?? "";
    let group = groups.get(ticket);
    if (group === undefined) {
      group = { ticket, rows: [] };
      groups.set(ticket, group);
    }
    group.rows.push(row);
  }
  return [...groups.values()];
}

/** The triage order: the groups, flattened. */
export function triageOrder<T extends WalkRow>(rows: readonly T[]): T[] {
  return triageGroups(rows).flatMap((group) => group.rows);
}

/** The walk: the questions waiting on the human, in the triage order of
 * the To decide list (grouped over those questions alone, so an answered
 * blocking question never pulls its ticket's group forward). */
export function walk<T extends WalkRow>(rows: readonly T[]): T[] {
  return triageOrder(rows.filter(toDecide));
}

export type WalkState = "walk" | "answered" | "waiting" | "resolved";

export interface WalkPosition {
  /** 1-based place in the walk; null outside it. */
  n: number | null;
  /** The walk's length — the M of "N of M". */
  m: number;
  state: WalkState;
  prev: string | null;
  next: string | null;
}

/** Where `qid` sits. `row` is the question itself when known (a resolved
 * one is not among `rows`, which hold only open + answered questions). */
export function walkPosition(rows: readonly WalkRow[], qid: string, row?: WalkRow): WalkPosition {
  const ordered = triageOrder(rows);
  const members = walk(rows);
  const self = row ?? ordered.find((candidate) => candidate.id === qid);
  const state: WalkState =
    self === undefined || self.status === "resolved"
      ? "resolved"
      : toDecide(self)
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
  // Outside the walk: the nearest members around its place in triage
  // order (a question not in the list at all has no place — next is the
  // first member).
  const place = ordered.findIndex((candidate) => candidate.id === qid);
  const before = place === -1 ? [] : ordered.slice(0, place).filter(toDecide);
  const after = place === -1 ? members : ordered.slice(place + 1).filter(toDecide);
  return {
    n: null,
    m: members.length,
    state,
    prev: before.length > 0 ? before[before.length - 1]!.id : null,
    next: after[0]?.id ?? null,
  };
}

/** Where to go after a decision on `current`: the first id after it in
 * `snapshot` (the triage order taken BEFORE the action) that is still in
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

/** The pause between a decision and the advance (the struck row shows). */
export const ADVANCE_MS = 600;
