// Status color mapping (TCK-0023): the spec's fixed semantic tokens for
// the canonical six, plus a DETERMINISTIC fallback for the product's
// free-form statuses (SPEC §4.1 — statuses are arbitrary strings once a
// project moves beyond the seeded set).
//
// LOGGED mapping: idea=--tk-status-idea(gray), backlog=--tk-status-backlog
// (slate), todo=--tk-status-todo(blue), doing=--tk-status-doing(amber),
// done=--tk-status-done(green), canceled=--tk-status-canceled(red).
// An unknown status hashes (FNV-1a, 32-bit) into the same six tokens in
// SPEC §4.1 order — same string in, same token out, on every load; no
// status ever renders uncolored.

export const STATUS_ORDER = ["idea", "backlog", "todo", "doing", "done", "canceled"] as const;

export type StatusToken =
  | "--tk-status-idea"
  | "--tk-status-backlog"
  | "--tk-status-todo"
  | "--tk-status-doing"
  | "--tk-status-done"
  | "--tk-status-canceled";

const KNOWN: Record<string, StatusToken> = {
  idea: "--tk-status-idea",
  backlog: "--tk-status-backlog",
  todo: "--tk-status-todo",
  doing: "--tk-status-doing",
  done: "--tk-status-done",
  canceled: "--tk-status-canceled",
};

/** FNV-1a (32-bit) — tiny, stable, no dependencies. */
function hashCode(text: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    hash ^= text.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

const FALLBACK_TOKENS: StatusToken[] = [
  "--tk-status-idea",
  "--tk-status-backlog",
  "--tk-status-todo",
  "--tk-status-doing",
  "--tk-status-done",
  "--tk-status-canceled",
];

/** The CSS custom property name for a status (see module docs). */
export function statusToken(status: string): StatusToken {
  const known = KNOWN[status];
  if (known) return known;
  return FALLBACK_TOKENS[hashCode(status) % FALLBACK_TOKENS.length] as StatusToken;
}

/** The token's variable value (for inline styles from JS). */
export function statusColor(status: string): string {
  return `var(${statusToken(status)})`;
}

/**
 * TCK-0101: the status color for TEXT. Five tokens are their own ink;
 * doing's fill amber is a graphic-only 3:1 in the light theme, so its
 * text rides the AA-safe `--tk-status-doing-ink` twin (tokens.css).
 * Same mapping (hash fallback included) as statusColor.
 */
export function statusInk(status: string): string {
  const token = statusToken(status);
  return token === "--tk-status-doing" ? "var(--tk-status-doing-ink)" : `var(${token})`;
}

/** Is this one of the canonical six? (Board column layout, filters.) */
export function isKnownStatus(status: string): boolean {
  return status in KNOWN;
}
