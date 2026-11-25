// Ticket templates (TCK-e97g, SPEC §4.9).

import { templatesList } from "../api/registry.ts";
import type { Template } from "../api/types.ts";
import { peekQuery, projectKey, refetch, useQuery, type QueryEntry } from "../state/queries.svelte.ts";

/** The templates of `code`, asked for again by each caller: they are files,
 * and no event tells that one changed. */
export function loadTemplates(code: string): QueryEntry<Template[]> {
  const key = projectKey(code, "/api/templates");
  const cached = peekQuery(key) !== undefined;
  const entry = useQuery<Template[]>(key, templatesList);
  if (cached) void refetch(key);
  return entry;
}

/** The ones to offer: without a problem, by title. */
export function usableTemplates(rows: Template[] | undefined): Template[] {
  // Defensive over the cache, as `buildPaletteCommands` is.
  if (!Array.isArray(rows)) return [];
  return rows
    .filter((row) => row.problem === undefined)
    .sort((a, b) => a.title.localeCompare(b.title));
}
