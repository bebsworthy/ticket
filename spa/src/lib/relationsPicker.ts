// Link-picker logic (TCK-0028) — the pure half of the shared picker, kept
// outside RelationsPanel so the behaviors under test (per-kind duplicate
// exclusion, suggestion ordering, keyboard movement) live without a DOM:
//
//   - exclusion is PER KIND, mirroring the store's duplicate guard (only
//     the exact stored edge is a Conflict): the OTHER lists' ids stay
//     selectable — adding one is what closes a cycle, which the product
//     permits and warns about (the amber banner);
//   - tombstones (the exact-id probe can surface them; list searches
//     cannot) render dimmed and unselectable, with the restore hint;
//   - suggestions (shared theme, then related) lead the EMPTY-query list.

import type { LinkIds, Ticket } from "../api/types.ts";
import type { LinkKindName } from "../api/links.ts";

/** The list an id is already linked in FOR `kind` (the duplicate edge). */
export function linkedForKind(id: string, kind: LinkKindName, links: LinkIds): boolean {
  if (kind === "blocks") return links.blocks.includes(id);
  if (kind === "blocked-by") return links.blocked_by.includes(id);
  // TCK-0116: the current parent is the one duplicate edge of its kind.
  if (kind === "parent") return (links.parent ?? null) === id;
  return links.related.includes(id);
}

/** True when the entry cannot be added as `kind` (self or duplicate edge). */
export function pickerExcluded(id: string, kind: LinkKindName, links: LinkIds, selfId: string): boolean {
  return id === selfId || linkedForKind(id, kind, links);
}

/** TCK-0116: a parent candidate the store would refuse as a cycle that is
 * already visible here — one of this ticket's own direct children (deeper
 * descendants are the server's cycle refusal, rendered inline). */
export function isOwnChild(id: string, links: LinkIds): boolean {
  return (links.children ?? []).includes(id);
}

/** A soft-deleted ticket — never a link target (the store guard refuses
 * it with the restore hint; the picker mirrors the refusal up front). */
export function isTombstone(ticket: Ticket): boolean {
  return ticket.deleted_at !== null;
}

/** TCK-0093: a blocker that no longer blocks — closed (done/canceled)
 * or tombstoned. The server's `open_blockers` count uses the same rule
 * (store list_tickets_with_counts), so the detail panel's dimmed chips
 * and the board's `⛓ blocked` badge agree. */
export function isSatisfiedBlocker(ticket: Ticket): boolean {
  return isTombstone(ticket) || ticket.status === "done" || ticket.status === "canceled";
}

/** One suggestion row: the ticket plus why it is here. */
export interface Suggestion {
  ticket: Ticket;
  why: "shared theme" | "related";
}

/** Build the suggestion list: shared-theme tickets first (minus self),
 * then related-linked tickets — deduped by id, self never included. */
export function buildSuggestions(
  sharedTheme: Ticket[],
  related: Ticket[],
  selfId: string,
): Suggestion[] {
  const out: Suggestion[] = [];
  const seen = new Set<string>([selfId]);
  for (const ticket of sharedTheme) {
    if (seen.has(ticket.id)) continue;
    seen.add(ticket.id);
    out.push({ ticket, why: "shared theme" });
  }
  for (const ticket of related) {
    if (seen.has(ticket.id)) continue;
    seen.add(ticket.id);
    out.push({ ticket, why: "related" });
  }
  return out;
}

/** The picker's visible list: suggestions lead only the EMPTY query —
 * once the user types, the search results own the list. */
export function combinePickerEntries(
  suggestions: Suggestion[],
  results: Ticket[],
  query: string,
): Array<{ ticket: Ticket; why?: Suggestion["why"] }> {
  if (query.trim().length > 0) return results.map((ticket) => ({ ticket }));
  const ids = new Set(suggestions.map((row) => row.ticket.id));
  return [...suggestions, ...results.filter((row) => !ids.has(row.id)).map((ticket) => ({ ticket }))];
}

/** Clamp-with-reset keyboard movement: arrows stay inside `[0, length)`,
 * `-1` (nothing highlighted) becomes `0` on either arrow. */
export function moveActive(current: number, delta: 1 | -1, length: number): number {
  if (length === 0) return -1;
  if (current < 0) return delta === 1 ? 0 : length - 1;
  return Math.min(length - 1, Math.max(0, current + delta));
}
