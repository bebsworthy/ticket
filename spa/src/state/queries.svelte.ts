// Query state (TCK-0023, spec "State & freshness"): plain in-memory cache
// keyed by resource URL — no redux/zustand (the "very simple" ethos, spec
// ruling). SSE events invalidate by key pattern (events/sse.ts drives it):
// task -> that ticket + the board list; comment/question -> the ticket;
// theme -> themes; sync -> everything visible.
//
// Project scoping (GATE-3 hardening, banked by TCK-0027/0028): queries the
// server answers PER PROJECT (the `/api/projects/<CODE>/…` routes — board
// lists, themes, questions, the ticket family; keys keep the
// project-relative path) are keyed `"<code>|<path>"` via
// projectKey(), so a warm in-SPA project switch can never serve another
// project's cached rows (the route remounts views, but the OLD keys live
// on — pre-scoping they were identical strings, so the fresh view rendered
// the prior project's data with no refetch). Registry/server-wide queries
// (/api/health, /api/projects) stay unscoped. `invalidate`/prefix matching
// strips the scope first, so every invalidation site keeps naming plain
// resource paths.
//
// Svelte 5 runes in a .svelte.ts module: per-key entries are class
// instances with $state fields, so any component reading `entry.data`
// re-renders on refetch. Entries stay cached after unmount (instant
// back-navigation); `mounted` tracks which keys a live view depends on,
// and invalidation refetches exactly those.

export class QueryEntry<T = unknown> {
  data = $state<T | undefined>(undefined);
  error = $state<unknown>(undefined);
  loading = $state(false);
  fetchedAt = $state(0);
  mounted = false;

  constructor(
    readonly key: string,
    readonly fetcher: () => Promise<T>,
  ) {}
}

/** Key a project-scoped resource: `"<code>|<path>"` (`code` null = the
 * unscoped registry/server-wide surface). */
export function projectKey(code: string | null, path: string): string {
  return code === null ? path : `${code}|${path}`;
}

/** The resource path of a key (the scope prefix, if any, stripped). */
function keyPath(key: string): string {
  const bar = key.indexOf("|");
  return bar === -1 ? key : key.slice(bar + 1);
}

const cache = new Map<string, QueryEntry<unknown>>();

function entry<T>(key: string, fetcher: () => Promise<T>): QueryEntry<T> {
  let found = cache.get(key);
  if (!found) {
    found = new QueryEntry<unknown>(key, fetcher as () => Promise<unknown>);
    cache.set(key, found);
  }
  return found as QueryEntry<T>;
}

/** Get-or-create + fetch-if-stale; mount-tracking is the component's $effect. */
export function useQuery<T>(key: string, fetcher: () => Promise<T>): QueryEntry<T> {
  // Fetch when never fetched or previously failed; components remount on
  // route change so a stable key is refetched only via invalidation.
  const q = entry<T>(key, fetcher);
  if (q.data === undefined && !q.loading) {
    q.loading = true;
    q.error = undefined;
    void fetcher()
      .then((data) => {
        q.data = data;
        q.fetchedAt = Date.now();
        q.error = undefined;
      })
      .catch((cause) => {
        q.error = cause;
      })
      .finally(() => {
        q.loading = false;
      });
  }
  return q;
}

/** The cached data for `key` WITHOUT fetching (undefined when absent) —
 * TCK-0116: the palette labels detail-scope commands from the mounted
 * detail's payload. */
export function peekQuery<T>(key: string): T | undefined {
  return cache.get(key)?.data as T | undefined;
}

/** Mark a mounted entry: register on mount, unregister on destroy. */
export function trackMounted<T>(q: QueryEntry<T>, isMounted: boolean): void {
  q.mounted = isMounted;
}

/**
 * Invalidate cached queries whose resource path matches `prefix` (exact
 * when `exact`; project scope prefixes are stripped first, so a prefix
 * like "/api/tasks" hits every project's entries); mounted matches refetch
 * immediately (SSE -> visible views), unmounted matches just go stale
 * (refetched on next mount... the cache entry is dropped, keeping it
 * simple and always-fresh).
 */
export function invalidate(prefix: string, exact = false): void {
  for (const [key, q] of cache) {
    const path = keyPath(key);
    const hit = exact ? path === prefix : path.startsWith(prefix);
    if (!hit) continue;
    if (q.mounted) {
      q.loading = true;
      void q.fetcher()
        .then((data) => {
          q.data = data;
          q.fetchedAt = Date.now();
          q.error = undefined;
        })
        .catch((cause) => {
          q.error = cause;
        })
        .finally(() => {
          q.loading = false;
        });
    } else {
      cache.delete(key);
    }
  }
}

/** Refetch every mounted query (gap frames, sync events, polling). */
export function refetchVisible(): void {
  for (const q of cache.values()) {
    if (!q.mounted || q.loading) continue;
    q.loading = true;
    void q.fetcher()
      .then((data) => {
        q.data = data;
        q.fetchedAt = Date.now();
        q.error = undefined;
      })
      .catch((cause) => {
        q.error = cause;
      })
      .finally(() => {
        q.loading = false;
      });
  }
}

/** Test hook: wipe the cache between cases. */
export function resetQueries(): void {
  cache.clear();
}
