// The "new ticket" request channel (UX review TCK-0033): one tiny runes
// module the shell's "+ New" button writes and the Board consumes. It has
// to survive the `{#key route}` remount — pressing "+ New" from Themes or
// Detail navigates to the board AND opens the composer there — so plain
// component state cannot carry it.
//
// TCK-0116: a request may carry a parent preset (`+ New child` from the
// relations panel, the card menu or the palette) — the composer opens with
// its parent field filled.

export const newTicket = $state<{ requested: boolean; parent: string | null }>({
  requested: false,
  parent: null,
});

/** Any surface may call this; the next mounted Board picks it up. */
export function requestNewTicket(preset: { parent?: string | null } = {}): void {
  newTicket.parent = preset.parent ?? null;
  newTicket.requested = true;
}

/** One-shot read: did someone ask for the composer since the last check?
 * Returns the request's preset (`false` when nothing is pending). */
export function consumeNewTicketRequest(): false | { parent: string | null } {
  if (!newTicket.requested) return false;
  newTicket.requested = false;
  const parent = newTicket.parent;
  newTicket.parent = null;
  return { parent };
}
