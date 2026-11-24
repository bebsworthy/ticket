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

/** The toast line for the tickets that entered todo without a spec; `named`
 * when the toast is about more tickets than these. */
export function noSpecLine(ids: string[], named = false): string {
  const who =
    ids.length > 1 ? `${ids.length} have no spec` : named ? `${ids[0]} has no spec` : "No spec yet";
  return `${who}. Todo means ready to implement.`;
}

/** A row's badge: in todo, spec blank (the Rust `todo_without_spec`). */
export function lacksSpec(row: { status: string; spec?: string }): boolean {
  return row.status === "todo" && row.spec !== undefined && row.spec.trim() === "";
}

/** The ticket's spec, open in the editor. */
export function specEditHref(id: string): string {
  return `/${id.slice(0, id.lastIndexOf("-"))}/t/${encodeURIComponent(id)}?tab=spec&edit=1`;
}
