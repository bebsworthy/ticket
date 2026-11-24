// Lookup by id (TCK-9hkw): the tickets and questions a text names.

import { globalRequest, withQuery } from "./envelope.ts";

export interface LookupRow {
  kind: "ticket" | "question";
  project: string;
  id: string;
  /** A question's ticket. */
  ticket: string | null;
  /** A question's text. */
  title: string;
  status: string;
  /** "word": the start of an id, from a text that may be an ordinary word. */
  match: "exact" | "partial" | "word";
}

/** The GLOBAL `GET /api/lookup`: the ids in `q`, in any project, `project`'s
 * first. */
export async function lookup(q: string, project: string | null): Promise<LookupRow[]> {
  const path = withQuery("/api/lookup", { q, project: project ?? undefined });
  const data = await globalRequest<{ rows: LookupRow[] }>("GET", path);
  return data.rows;
}
