// The "new ticket" request channel (UX review TCK-0033): one tiny runes
// module the shell's "+ New" button writes and the Board consumes. It has
// to survive the `{#key route}` remount — pressing "+ New" from Themes or
// Detail navigates to the board AND opens the composer there — so plain
// component state cannot carry it.

export const newTicket = $state({ requested: false });

/** Any surface may call this; the next mounted Board picks it up. */
export function requestNewTicket(): void {
  newTicket.requested = true;
}

/** One-shot read: did someone ask for the composer since the last check? */
export function consumeNewTicketRequest(): boolean {
  if (!newTicket.requested) return false;
  newTicket.requested = false;
  return true;
}
