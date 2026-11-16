// "Edited after you saw it" (TCK-paa6) — a per-browser viewer convenience.
// No API has a per-human "seen" notion, so this browser keeps a map of
// qid → the question's `edited` stamp ("" when never edited) as of the
// decision panel's last render of it. A question edited since shows the
// marker until it is next opened. Storage can be missing or throw (a
// private window, blocked site data): every access is guarded, and the
// panel renders the same without it (just no marker).

import type { QuestionView } from "../api/types.ts";

const KEY = "ticket.questionSeen";
/** Keep the map bounded: the oldest records go first. */
const LIMIT = 500;

function read(): Record<string, string> {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)
      ? (parsed as Record<string, string>)
      : {};
  } catch {
    return {};
  }
}

function write(map: Record<string, string>): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(map));
  } catch {
    // Storage unavailable: no marker next time, nothing else changes.
  }
}

/** Whether `view` was edited after this browser last showed it. */
export function editedSinceSeen(view: Pick<QuestionView, "id" | "edited">): boolean {
  if (!view.edited) return false;
  const seen = read()[view.id];
  return seen !== undefined && seen !== view.edited;
}

/** Record that this browser has shown `view` as it is now. */
export function markSeen(view: Pick<QuestionView, "id" | "edited">): void {
  const map = read();
  const stamp = view.edited ?? "";
  if (map[view.id] === stamp) return;
  delete map[view.id];
  map[view.id] = stamp;
  const ids = Object.keys(map);
  for (const id of ids.slice(0, Math.max(0, ids.length - LIMIT))) delete map[id];
  write(map);
}
