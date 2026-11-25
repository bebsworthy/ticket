// Themes + search + sync + projects + health resources — the TCK-0020
// route table's registry-level surfaces (small enough to share a file;
// the split follows resource families, not line count).

import { request, withQuery } from "./envelope.ts";
import type { HealthData, ProjectRow, SearchRow, SyncData, Template, ThemeRow } from "./types.ts";

// --- themes ------------------------------------------------------------------------

export function themesList(): Promise<ThemeRow[]> {
  return request("GET", "/api/themes");
}

export function themeAdd(body: {
  name: string;
  slug?: string;
  description?: string;
  color?: string;
}): Promise<{ theme: ThemeRow; changed: unknown }> {
  return request("POST", "/api/themes", body);
}

export function themeRename(
  slug: string,
  patch: { name?: string; description?: string | null; color?: string | null },
): Promise<{ theme: ThemeRow; changed: unknown }> {
  return request("PATCH", `/api/themes/${encodeURIComponent(slug)}`, patch);
}

export function themeDelete(slug: string): Promise<{ deleted: string }> {
  return request("DELETE", `/api/themes/${encodeURIComponent(slug)}`);
}

// --- templates (TCK-e97g) ------------------------------------------------------------

export function templatesList(): Promise<Template[]> {
  return request("GET", "/api/templates");
}

// --- search ------------------------------------------------------------------------

export type SearchScope = "title" | "desc" | "spec" | "report" | "comments" | "questions" | "all";

export function search(
  q: string,
  scope?: SearchScope,
  limit?: number,
): Promise<SearchRow[]> {
  return request("GET", withQuery("/api/search", { q, scope, limit }));
}

// --- sync --------------------------------------------------------------------------

/** READ-ONLY audit: remaining conflicts carry the byte-pinned commands. */
export function syncAudit(all = false): Promise<SyncData> {
  return request("GET", withQuery("/api/sync", { all: all ? 1 : undefined }));
}

export interface SyncRunBody {
  keep_file?: string | string[];
  keep_db?: string | string[];
  repair?: boolean;
  reindex?: boolean;
  all?: boolean;
}

export function syncRun(body: SyncRunBody = {}): Promise<SyncData> {
  return request("POST", "/api/sync", body);
}

// --- projects / health ----------------------------------------------------------------

/** The switcher's raw material — registry rows, counts `null` when closed. */
export function projectsList(): Promise<ProjectRow[]> {
  return request("GET", "/api/projects");
}

export function health(): Promise<HealthData> {
  return request("GET", "/api/health");
}
