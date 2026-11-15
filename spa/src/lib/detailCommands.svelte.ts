// The detail-page command channel (TCK-c04z): "Restore this ticket" from
// the ⌘K palette runs the mounted Detail's own restore (the banner's
// button — same call, same invalidations, toast and parent hints). The
// request names the ticket; the Detail mounted for that id consumes it
// once (the relationsCommands pattern).

export const detailCommands = $state<{ restoreFor: string | null }>({ restoreFor: null });

/** Ask the Detail mounted for `id` to restore it. */
export function requestRestore(id: string): void {
  detailCommands.restoreFor = id;
}

/** One-shot read for the Detail mounted for `id`. */
export function consumeRestore(id: string): boolean {
  if (detailCommands.restoreFor !== id) return false;
  detailCommands.restoreFor = null;
  return true;
}
