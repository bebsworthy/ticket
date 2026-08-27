// The board's column model + the optimistic-move state machine (TCK-0024
// spec "DnD & moves") — pure, unit-tested functions; Board.svelte only
// wires them to queries and DOM.
//
// Optimistic move contract: a pending move is an OVERRIDE (ticket id →
// target status) layered over the fetched rows. Columns derive from the
// overridden rows, so:
//
//   - success  → the PATCH's authoritative Ticket (closed_at set/cleared
//     SERVER-side, SPEC §4.1 — the client never computes it) replaces the
//     row in its real group and the override clears;
//   - failure  → the override clears and the card snaps back (rollback);
//   - 409 ok:true (ConflictError) → the mutation committed with drift, so
//     the override clears AND the lists refetch for the truth.
//
// Reordering guard: PATCH responses can arrive out of dispatch order (two
// rapid moves on one card). Every move claims a per-card sequence
// (claimMove); a success response only merges while it is still the
// card's NEWEST dispatched move (applyMoveResponse) — a superseded
// response is dropped instead of flickering the card back.
//
// Drop position inside a column is irrelevant: every list is sorted by the
// board's sort mode — `num` (server order) or urgency (TCK-0041:
// priority rank, then `num`) — re-sorted after local merges.

import type { Ticket } from "../api/types.ts";
import { STATUS_ORDER, isKnownStatus } from "./statusColor.ts";
import { priorityRank } from "./priority.ts";
import { clientTextMatch } from "./boardFilters.ts";

export interface Column {
  status: string;
  tickets: Ticket[];
}

export interface BoardModel {
  /** idea · backlog · todo · doing — always all four, counts included. */
  open: Column[];
  /** done · canceled — rendered inside the Closed group. */
  closed: Column[];
  /** Unknown (free-form) statuses from either fetch, in one bucket. */
  other: Column | null;
  /** done + canceled ticket count (the Closed header's number). */
  closedCount: number;
}

export type StatusOverrides = Record<string, string>;

/** Column ordering (TCK-0041): creation order, or urgency (priority rank
 * ascending — urgent first, none last — ties by `num`). Mirrors the SQL
 * CASE behind `ticket list --sort priority`. */
export type SortMode = "created" | "priority";

/** What a card hands the board when its press crosses the drag threshold. */
export interface DragGrab {
  /** Press origin (client coords) — the threshold anchor. */
  x: number;
  y: number;
  /** Grab point inside the card (client coords) — the ghost's offset. */
  offX: number;
  offY: number;
  /** The card's width — the fixed-position ghost keeps it. */
  width: number;
}

function sortTickets(rows: Ticket[], mode: SortMode): Ticket[] {
  if (mode === "priority") {
    return [...rows].sort((a, b) => priorityRank(a.priority) - priorityRank(b.priority) || a.num - b.num);
  }
  return [...rows].sort((a, b) => a.num - b.num);
}

/** The six canonical statuses split by group. */
export const OPEN_STATUSES: string[] = STATUS_ORDER.filter(
  (status) => status !== "done" && status !== "canceled",
);
export const CLOSED_STATUSES: string[] = STATUS_ORDER.filter(
  (status) => status === "done" || status === "canceled",
);

/** Group `rows` into the board's columns under overrides + text filter. */
export function buildBoard(
  openRows: Ticket[],
  closedRows: Ticket[],
  overrides: StatusOverrides,
  q: string,
  sort: SortMode = "created",
): BoardModel {
  const buckets = new Map<string, Ticket[]>();
  const bucket = (status: string): Ticket[] => {
    let found = buckets.get(status);
    if (!found) {
      found = [];
      buckets.set(status, found);
    }
    return found;
  };
  const place = (ticket: Ticket): void => {
    const effective = overrides[ticket.id] ?? ticket.status;
    if (!clientTextMatch(ticket.title, q)) return;
    bucket(isKnownStatus(effective) ? effective : "other").push({ ...ticket, status: effective });
  };
  for (const ticket of openRows) place(ticket);
  for (const ticket of closedRows) place(ticket);
  return {
    open: OPEN_STATUSES.map((status) => ({ status, tickets: sortTickets(buckets.get(status) ?? [], sort) })),
    closed: CLOSED_STATUSES.map((status) => ({ status, tickets: sortTickets(buckets.get(status) ?? [], sort) })),
    other: (buckets.get("other") ?? []).length > 0
      ? { status: "other", tickets: sortTickets(buckets.get("other") as Ticket[], sort) }
      : null,
    closedCount: CLOSED_STATUSES.reduce(
      (sum, status) => sum + (buckets.get(status)?.length ?? 0),
      0,
    ),
  };
}

/** The ticket's effective status under overrides (menu + drag checks). */
export function effectiveStatus(ticket: Ticket, overrides: StatusOverrides): string {
  return overrides[ticket.id] ?? ticket.status;
}

/** Success path: merge the PATCH's authoritative row into the two lists. */
export function mergeServerTicket(
  openRows: Ticket[],
  closedRows: Ticket[],
  ticket: Ticket,
  sort: SortMode = "created",
): { open: Ticket[]; closed: Ticket[] } {
  const without = (rows: Ticket[], id: string): Ticket[] => rows.filter((row) => row.id !== id);
  const open = without(openRows, ticket.id);
  const closed = without(closedRows, ticket.id);
  // The server already set/cleared closed_at per the target status; the
  // client just routes the row to its group (SPEC §4.1 — server-side).
  const goesClosed = isKnownStatus(ticket.status) && CLOSED_STATUSES.includes(ticket.status);
  return goesClosed
    ? { open, closed: sortTickets([...closed, ticket], sort) }
    : { open: sortTickets([...open, ticket], sort), closed };
}

// --- out-of-order PATCH guard --------------------------------------------------------

/** Per-card dispatched-move sequences (see the header's reordering note). */
export type MoveSeqs = Record<string, number>;

/** Dispatch side: claim the next sequence for a move on `id` (mutates `seqs`). */
export function claimMove(seqs: MoveSeqs, id: string): number {
  const next = (seqs[id] ?? 0) + 1;
  seqs[id] = next;
  return next;
}

/** Is `seq` still the newest dispatched move for `id`? */
export function isCurrentMove(seqs: MoveSeqs, id: string, seq: number): boolean {
  return seqs[id] === seq;
}

/**
 * Success side, under arrival reordering: merge the PATCH's authoritative
 * row and release its override only while `seq` is still the card's newest
 * dispatched move — a superseded (stale) response is dropped (null) so it
 * cannot flicker the card back to an older status.
 */
export function applyMoveResponse(
  openRows: Ticket[],
  closedRows: Ticket[],
  overrides: StatusOverrides,
  seqs: MoveSeqs,
  seq: number,
  ticket: Ticket,
  sort: SortMode = "created",
): { open: Ticket[]; closed: Ticket[]; overrides: StatusOverrides } | null {
  if (!isCurrentMove(seqs, ticket.id, seq)) return null;
  const merged = mergeServerTicket(openRows, closedRows, ticket, sort);
  const nextOverrides = { ...overrides };
  delete nextOverrides[ticket.id];
  return { open: merged.open, closed: merged.closed, overrides: nextOverrides };
}
