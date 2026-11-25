// Advice with a kind (TCK-ma7j): what a mutation says beside its result,
// as `{kind, message, data}` objects among the strings of `data.warnings`
// (SPEC §6). The HTTP status stays 200. `message` is CLI text; the UI words
// each kind itself and turns the recipes into buttons.

/** One `data.warnings[]` object (envelope.rs `Advice`). */
export interface Advice {
  kind: string;
  message: string;
  data: { id: string };
}

/** The `open_blockers` data: a ticket that started, and what blocks it
 * (`via`: the blocked ancestor, for an inherited blocker). */
export interface OpenBlockers {
  id: string;
  blockers: { blocker: string; via: string | null }[];
}

/** `data.warnings` holds strings (drift, parent rule) and advice. */
export type Warning = string | Advice;

/** The string entries of a payload's `data.warnings`. */
export function warningTexts(data: unknown): string[] {
  return warnings(data).filter((entry): entry is string => typeof entry === "string");
}

function warnings(data: unknown): Warning[] {
  const entries = (data as { warnings?: Warning[] } | null | undefined)?.warnings;
  return Array.isArray(entries) ? entries : [];
}

/** The ids this mutation left in todo without a spec. */
export function todoWithoutSpec(data: unknown): string[] {
  return warnings(data).flatMap((entry) =>
    typeof entry === "object" && entry.kind === "todo_without_spec" ? [entry.data.id] : [],
  );
}

/** The tickets this mutation started with open blockers (TCK-8aa8). */
export function openBlockers(data: unknown): OpenBlockers[] {
  return warnings(data).flatMap((entry) =>
    typeof entry === "object" && entry.kind === "open_blockers" ? [entry.data as OpenBlockers] : [],
  );
}

/** The toast line for the tickets that started blocked; `named` when the
 * toast is about more tickets than these. */
export function blockedLine(started: OpenBlockers[], named = false): string {
  if (started.length > 1) return `${started.length} have open blockers.`;
  const { id, blockers } = started[0]!;
  const names = blockers.slice(0, 3).map(({ blocker, via }) => (via ? `${blocker} (via ${via})` : blocker));
  const more = blockers.length > 3 ? ` and ${blockers.length - 3} more` : "";
  return `${named ? `${id} is blocked` : "Blocked"} by ${names.join(", ")}${more}.`;
}

/** The toast's "Open blocker" and the ticket it opens: the first of them,
 * by its id when there are several. Null when nothing started blocked. */
export function blockerAction(started: OpenBlockers[]): { label: string; id: string } | null {
  const ids = [...new Set(started.flatMap((entry) => entry.blockers.map(({ blocker }) => blocker)))];
  const id = ids[0];
  if (id === undefined) return null;
  return { label: ids.length === 1 ? "Open blocker" : `Open ${id}`, id };
}

/** The toast line for the tickets that entered todo without a spec; `named`
 * when the toast is about more tickets than these. */
export function noSpecLine(ids: string[], named = false): string {
  const who =
    ids.length > 1 ? `${ids.length} have no spec` : named ? `${ids[0]} has no spec` : "No spec yet";
  return `${who}. Todo means ready to implement.`;
}

/** A row's badge: in todo, spec blank (the Rust `todo_without_spec`). Only
 * the server knows what is blank (TCK-e97g: a skeleton is). */
export function lacksSpec(row: { status: string; spec_blank?: boolean }): boolean {
  return row.status === "todo" && row.spec_blank === true;
}

/** The ticket's spec, open in the editor. */
export function specEditHref(id: string): string {
  return `/${id.slice(0, id.lastIndexOf("-"))}/t/${encodeURIComponent(id)}?tab=spec&edit=1`;
}
