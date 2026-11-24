// What changed since the human's last visit (TCK-sscm) — `GET /api/changes`
// and the one way to move the mark, `POST /api/changes/seen`.

import { request } from "./envelope.ts";
import type { ChangesData } from "./types.ts";

export function changesGet(): Promise<ChangesData> {
  return request<ChangesData>("GET", "/api/changes");
}

/** `token` is the list's: another state than the one it showed is refused
 * (409 `conflict`). */
export function changesSeen(token: string, code: string): Promise<{ marked: string }> {
  return request<{ marked: string }>("POST", "/api/changes/seen", { token }, code);
}
