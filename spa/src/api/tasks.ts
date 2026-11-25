// Tasks resource — mirrors the TCK-0020 route table 1:1
// (crates/ticket/src/server/api.rs).

import { request, withQuery } from "./envelope.ts";
import type {
  ContentData,
  ContentSetData,
  ContentTarget,
  SimilarData,
  TaskBriefData,
  TaskChainData,
  TaskListData,
  TaskShowData,
  Ticket,
} from "./types.ts";
import type { HintedData } from "../lib/parents.ts";

export interface TaskListQuery {
  status?: string[];
  theme?: string[];
  release?: number;
  q?: string;
  /** TCK-yj16: only what this query keeps. */
  query?: string;
  limit?: number;
  /** TCK-0116: direct children of this parent id. */
  parent?: string;
  /** TCK-p3gf: only tickets that can start now (SPEC §4.4). */
  ready?: 1;
}

export function tasksList(query: TaskListQuery = {}): Promise<TaskListData> {
  return request<TaskListData>(
    "GET",
    withQuery("/api/tasks", { ...query }),
  );
}

export function taskCreate(body: {
  title: string;
  status?: string;
  /** Null is none, whatever the template says. */
  theme?: string | null;
  release?: number | null;
  /** TCK-0116: the new ticket's parent (create-only). */
  parent?: string | null;
  /** TCK-e97g: the template it starts from (create-only). */
  template?: string;
}): Promise<{ id: string; ticket: Ticket } & HintedData> {
  // The created payload is `{id, ticket}` (task::new_with) — TCK-0098
  // types it honestly (the composer hands the row to the board).
  return request("POST", "/api/tasks", body);
}

/** `code`: the ticket's project, when it is not the active route's. */
export function taskShow(id: string, code?: string): Promise<TaskShowData> {
  return request("GET", `/api/tasks/${encodeURIComponent(id)}`, undefined, code);
}

/** The transitive blocked-by path (TCK-0028's chain line): direct blocker
 * first, terminal root last; `chain` is empty when unblocked. */
export function taskChain(id: string): Promise<TaskChainData> {
  return request("GET", `/api/tasks/${encodeURIComponent(id)}/chain`);
}

/** The paste-ready agent briefing (TCK-0064) — the same markdown the CLI's
 * `ticket task <ID> brief` prints, verbatim in `data.brief`. */
export function taskBrief(id: string): Promise<TaskBriefData> {
  return request("GET", `/api/tasks/${encodeURIComponent(id)}/brief`);
}

/** The similar-tickets rows for the detail sidebar (TCK-0060): engine-
 * tagged — cosine rows (`engine: "embeddings"`) on embeddings builds,
 * scoreless title-snippet rows (`engine: "fts"`) on the fallback every
 * default build serves. */
export function taskSimilar(id: string): Promise<SimilarData> {
  return request("GET", `/api/tasks/${encodeURIComponent(id)}/similar`);
}

/** The raw merge-patch body IS the CLI patch (JSON string, stdin shape).
 * TCK-0137: a patch carrying `expect_revision` is a checked write (a
 * stale one throws the stale-write `ApiError` — `isStaleWrite`). */
export function taskUpdate(
  id: string,
  patch: string,
): Promise<{ ticket: Ticket; changed: unknown } & HintedData> {
  return request("PATCH", `/api/tasks/${encodeURIComponent(id)}`, patch);
}

export function taskDelete(id: string, purge = false): Promise<HintedData> {
  const path = purge
    ? withQuery(`/api/tasks/${encodeURIComponent(id)}`, { purge: 1 })
    : `/api/tasks/${encodeURIComponent(id)}`;
  return request("DELETE", path, purge ? { confirm: `purge ${id}` } : undefined);
}

export function taskRestore(id: string): Promise<HintedData> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/restore`, undefined);
}

export function contentGet(id: string, target: ContentTarget): Promise<ContentData> {
  return request("GET", `/api/tasks/${encodeURIComponent(id)}/${target}`);
}

/** TCK-0137: `expectRevision` (the revision the editor loaded) makes the
 * save a checked write — a ticket changed since is a stale-write
 * `ApiError` (409 `ok:false` `conflict`, see `isStaleWrite`), nothing
 * written. */
export function contentSet(
  id: string,
  target: ContentTarget,
  content: string,
  expectRevision?: string | null,
): Promise<ContentSetData> {
  const body: { content: string; expect_revision?: string } = { content };
  if (expectRevision) body.expect_revision = expectRevision;
  return request("PUT", `/api/tasks/${encodeURIComponent(id)}/${target}`, body);
}

/** TCK-0137: `task <ID> claim` — the server's actor takes the ticket
 * (assignee + doing, atomically); a held ticket is a 409 `ok:false`. */
export function taskClaim(id: string): Promise<{ ticket: Ticket; changed: unknown } & HintedData> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/claim`, undefined);
}

/** TCK-0137: `task <ID> unclaim`. */
export function taskUnclaim(id: string): Promise<{ ticket: Ticket; changed: unknown }> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/unclaim`, undefined);
}

export function contentAppend(id: string, target: ContentTarget, content: string): Promise<unknown> {
  return request("POST", `/api/tasks/${encodeURIComponent(id)}/${target}/append`, { content });
}
