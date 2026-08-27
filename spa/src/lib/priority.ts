// Priority vocabulary + ordering + color tokens (TCK-0041). Mirrors the
// Rust `Priority` enum word-for-word; the sort rank must match the SQL
// CASE in store/tickets.rs (urgent first, none last, ties by num) so the
// CLI's `--sort priority` and the board agree on what "urgency order"
// means. Unknown words (a future level, a hand-edited DB) sort last but
// still render — same fail-soft stance as statusColor's fallback.

export const PRIORITY_ORDER = ["urgent", "high", "medium", "low", "none"] as const;

export type Priority = (typeof PRIORITY_ORDER)[number];

export type PriorityToken =
  | "--tk-priority-urgent"
  | "--tk-priority-high"
  | "--tk-priority-medium"
  | "--tk-priority-low";

const TOKENS: Record<Exclude<Priority, "none">, PriorityToken> = {
  urgent: "--tk-priority-urgent",
  high: "--tk-priority-high",
  medium: "--tk-priority-medium",
  low: "--tk-priority-low",
};

/** Sort rank: urgent 0 … none 4 (the SQL CASE and the tests pin this). */
export function priorityRank(priority: string): number {
  const index = (PRIORITY_ORDER as readonly string[]).indexOf(priority);
  return index === -1 ? PRIORITY_ORDER.length : index;
}

/** The CSS custom property for a set priority (`none`/unknown → accent). */
export function priorityToken(priority: string): PriorityToken | "--tk-accent" {
  if (priority in TOKENS) {
    return TOKENS[priority as Exclude<Priority, "none">];
  }
  return "--tk-accent";
}

/** The token's variable value (for inline styles from JS). */
export function priorityColor(priority: string): string {
  return `var(${priorityToken(priority)})`;
}
