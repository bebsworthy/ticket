// Where a status change's reasons are shown (TCK-s19b).

import type { StatusNote } from "../api/types.ts";

/** The notes on one status entry. The server has already matched them
 * (status_notes.rs `join`), so the two fields compare exactly. */
export function notesOn(
  notes: StatusNote[] | undefined,
  status: string,
  since: string,
): StatusNote[] {
  return (notes ?? []).filter((note) => note.status === status && note.since === since);
}
