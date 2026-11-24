// Ticket references (TCK-ag4w): the tickets behind the ids a text names.

import { request, withQuery } from "./envelope.ts";

export interface RefRow {
  /** The id as asked for: canonical or a legacy alias. */
  ref: string;
  /** The ticket's canonical id. */
  id: string;
  title: string;
  status: string;
  deleted: boolean;
}

/** `GET …/refs?id=…`: one row per id that names a ticket of `code`. */
export function ticketRefs(code: string, ids: string[]): Promise<{ rows: RefRow[] }> {
  return request("GET", withQuery("/api/refs", { id: ids }), undefined, code);
}
