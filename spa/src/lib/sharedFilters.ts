// The filters every ticket view shares (TCK-jg75): text, theme, release
// and parent, with one URL form. Each view adds its own parameters to it
// (lib/boardFilters.ts, lib/history.ts).

export interface SharedFilters {
  /** Theme slug (exact match), null = all themes. */
  theme: string | null;
  /** Release number (exact match), null = all releases. */
  release: number | null;
  /** Raw text filter (title or id fragment). */
  q: string;
  /** Direct children of this parent id (TCK-0116), null = no filter. */
  parent: string | null;
}

export function noSharedFilters(): SharedFilters {
  return { theme: null, release: null, q: "", parent: null };
}

export function searchParams(search: string): URLSearchParams {
  return new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
}

/** Lenient: an empty or malformed value is "no filter". */
export function parseSharedFilters(search: string): SharedFilters {
  const params = searchParams(search);
  const release = params.get("release");
  return {
    theme: params.get("theme") || null,
    release: release !== null && /^\d+$/.test(release) ? Number(release) : null,
    q: params.get("q") ?? "",
    parent: params.get("parent") || null,
  };
}

/** The canonical parameters (absent = no filter), in URL order. */
export function sharedFiltersParams(filters: SharedFilters): URLSearchParams {
  const params = new URLSearchParams();
  if (filters.theme) params.set("theme", filters.theme);
  if (filters.release !== null) params.set("release", String(filters.release));
  if (filters.q) params.set("q", filters.q);
  if (filters.parent) params.set("parent", filters.parent);
  return params;
}

/** How many of them narrow the view. */
export function sharedFilterCount(filters: SharedFilters): number {
  return (
    (filters.theme !== null ? 1 : 0) +
    (filters.release !== null ? 1 : 0) +
    (filters.q.trim().length > 0 ? 1 : 0) +
    (filters.parent ? 1 : 0)
  );
}
