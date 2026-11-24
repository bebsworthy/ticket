// Reason notes on status changes (TCK-s19b): which toast offers "Add
// reason", and the write. The note goes on the change the toast is about,
// so a ticket that has moved since takes none.

import { ConflictError } from "../api/envelope.ts";
import { invalidate } from "../state/queries.svelte.ts";
import { taskShow, taskUpdate } from "../api/tasks.ts";
import type { Ticket } from "../api/types.ts";
import { openBlockers, todoWithoutSpec } from "./advice.ts";
import { hintsOf } from "./parents.ts";
import { enqueueWrite } from "./writeQueue.ts";

/** The server's limit (status_notes.rs `MAX_REASON_CHARS`). */
export const MAX_REASON = 500;

/** A status change that can take a reason. */
export interface ReasonTarget {
  id: string;
  status: string;
  since: string;
}

/** The change a mutation warned about, or undefined: the advice, and the
 * parent warnings (the other parent hints are suggestions). */
export function reasonTarget(data: unknown): ReasonTarget | undefined {
  const ticket = (data as { ticket?: Ticket } | null | undefined)?.ticket;
  const warned =
    todoWithoutSpec(data).length > 0 ||
    openBlockers(data).length > 0 ||
    hintsOf(data).some((hint) => hint.kind === "open_children" || hint.kind === "reopen");
  return ticket && warned
    ? { id: ticket.id, status: ticket.status, since: ticket.status_changed_at }
    : undefined;
}

/** Note `text` on the change. Throws what to tell the user. */
export function addReason(target: ReasonTarget, text: string): Promise<void> {
  const { id, status, since } = target;
  return enqueueWrite(id, async () => {
    const { ticket } = await taskShow(id);
    if (ticket.status !== status || ticket.status_changed_at !== since) {
      throw new Error(`${id} has moved since. No reason added.`);
    }
    const patch = { status, reason: text, expect_revision: ticket.revision };
    try {
      await taskUpdate(id, JSON.stringify(patch));
    } catch (error) {
      // Committed; only the files need attention.
      if (!(error instanceof ConflictError)) throw error;
    }
    void invalidate(`/api/tasks/${id}`);
    void invalidate("/api/history");
  });
}
