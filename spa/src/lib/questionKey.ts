// TCK-st5d: what names a question. A qid is only unique inside its project
// (legacy ids like `q-000045` exist in many), so everything the SPA keys by
// question — selection, drafts, seen stamps, the cross-project inbox's
// `?q=` — keys by project + qid.

import { resolveFocusQid } from "./questions.ts";

export function questionKey(project: string, qid: string): string {
  return `${project}.${qid}`;
}

export function keyOf(row: { project: string; id: string }): string {
  return questionKey(row.project, row.id);
}

/** The row a `?q=` names: `<CODE>.<qid>`, or a bare qid (the first match).
 * A legacy id resolves through `was`. */
export function findQuestion<T extends { project: string; id: string; was?: string }>(
  ref: string | null,
  rows: readonly T[],
): T | undefined {
  if (ref === null) return undefined;
  const dot = ref.indexOf(".");
  const pool = dot === -1 ? rows : rows.filter((row) => row.project === ref.slice(0, dot));
  const qid = resolveFocusQid(ref.slice(dot + 1), pool);
  return pool.find((row) => row.id === qid);
}
