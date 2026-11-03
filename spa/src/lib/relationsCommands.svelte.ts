// The relations-panel command channel (TCK-0116): "Set parent…" from the
// card menu or the ⌘K palette opens the RelationsPanel's picker preset to
// the parent kind. The request names the ticket; the panel mounted for
// that id (detail page or the board's peek — the peek may mount AFTER the
// request, which is why plain component state cannot carry it) consumes
// it once.

export const relationsCommands = $state<{ pickParentFor: string | null }>({ pickParentFor: null });

/** Ask the panel for `id` to open its picker on the Parent kind. */
export function requestParentPicker(id: string): void {
  relationsCommands.pickParentFor = id;
}

/** One-shot read for the panel mounted for `id`. */
export function consumeParentPicker(id: string): boolean {
  if (relationsCommands.pickParentFor !== id) return false;
  relationsCommands.pickParentFor = null;
  return true;
}
