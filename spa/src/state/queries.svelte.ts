// Query state (TCK-0023, spec "State & freshness"): plain in-memory cache
// keyed by resource URL — no redux/zustand (the "very simple" ethos, spec
// ruling). SSE events invalidate by key pattern (events/sse.ts drives it):
// task -> that ticket + the board list; comment/question -> the ticket;
// theme -> themes; sync -> everything visible.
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

/** Mark a mounted entry: register on mount, unregister on destroy. */
export function trackMounted<T>(q: QueryEntry<T>, isMounted: boolean): void {
  q.mounted = isMounted;
}

/**
 * Invalidate cached queries whose key matches `prefix` (exact when
 * `exact`); mounted matches refetch immediately (SSE -> visible views),
 * unmounted matches just go stale (refetched on next mount... the cache
 * entry is dropped, keeping it simple and always-fresh).
 */
export function invalidate(prefix: string, exact = false): void {
  for (const [key, q] of cache) {
    const hit = exact ? key === prefix : key.startsWith(prefix);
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
