// "Edited after you saw it" (TCK-paa6) — a per-browser viewer convenience.
// No API has a per-human "seen" notion, so this browser keeps a map of
// question → its `edited` stamp ("" when never edited) as of the decision
// panel's last render of it, keyed by project + qid (TCK-st5d; records
// keyed by a bare qid are no longer read, and age out). A question edited
// since shows the marker until it is next opened. Storage can be missing or
// throw (a private window, blocked site data): every access is guarded, and
// the panel renders the same without it (just no marker).

import type { QuestionView } from "../api/types.ts";
import { questionKey } from "./questionKey.ts";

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

/** Whether `project`'s `view` was edited after this browser last showed it. */
export function editedSinceSeen(project: string, view: Pick<QuestionView, "id" | "edited">): boolean {
  if (!view.edited) return false;
  const seen = read()[questionKey(project, view.id)];
  return seen !== undefined && seen !== view.edited;
}

/** Record that this browser has shown `view` as it is now. */
export function markSeen(project: string, view: Pick<QuestionView, "id" | "edited">): void {
  const map = read();
  const key = questionKey(project, view.id);
  const stamp = view.edited ?? "";
  if (map[key] === stamp) return;
  delete map[key];
  map[key] = stamp;
  const ids = Object.keys(map);
  for (const id of ids.slice(0, Math.max(0, ids.length - LIMIT))) delete map[id];
  write(map);
}
