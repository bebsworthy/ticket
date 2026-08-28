// The board command channel (TCK-0055): the new-ticket request channel
// (newTicket.svelte.ts) generalized from one bit to a QUEUE of view
// commands. Any surface (today: the ⌘K palette's board-scope commands)
// enqueues; the mounted Board drains in an $effect and applies each one
// through the SAME functions its own controls call — setFilter /
// clearFilters / setSort / toggleClosed — so URL sync, localStorage, and
// fetch behavior can never drift from the pointer path. Plain component
// state cannot carry the handoff (the `{#key route}` remount), hence a
// runes module.
//
// v1 ships filter/sort/clear/toggle-closed only. The shape already
// documents the v1.5 selection actors (move-selected, set-priority-
// selected, copy-selected-id): `selectedId` is a one-way MIRROR of the
// board's j/k cursor that the palette will label those commands from —
// the board writes it, nobody consumes it yet.

import type { SortMode } from "./boardModel.ts";

export type BoardCommand =
  | { kind: "set-filter"; theme?: string | null; release?: number | null }
  | { kind: "clear-filters" }
  | { kind: "set-sort"; sort: SortMode }
  | { kind: "toggle-closed" };

export const boardCommands = $state<{ pending: BoardCommand[]; selectedId: string | null }>({
  pending: [],
  selectedId: null,
});

/** Any surface may enqueue; the next mounted Board drains in order. */
export function requestBoardCommand(cmd: BoardCommand): void {
  boardCommands.pending.push(cmd);
}

/**
 * One-shot read: everything queued since the last drain, in order. An
 * empty drain assigns nothing — the Board's drain effect tracks this
 * array, and a write-per-read would re-trigger it forever.
 */
const EMPTY: BoardCommand[] = [];
export function drainBoardCommands(): BoardCommand[] {
  const out = boardCommands.pending;
  if (out.length === 0) return EMPTY;
  boardCommands.pending = [];
  return out;
}
