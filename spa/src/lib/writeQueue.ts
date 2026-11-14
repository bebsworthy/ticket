// TCK-0137: per-ticket write serialization. Every Detail write carries
// `expect_revision` (the revision the view last saw), so two writes in
// flight for one ticket would stale each other — a quick status-then-theme
// pair must not trip its own revision. The queue runs one write at a time
// per key, in submission order; the next write reads the revision AFTER
// the previous one landed (its task runs only then). A failed write never
// blocks the queue.

const tails = new Map<string, Promise<unknown>>();

/** Run `task` after every write queued before it for `key`. */
export function enqueueWrite<T>(key: string, task: () => Promise<T>): Promise<T> {
  const previous = tails.get(key) ?? Promise.resolve();
  const next = previous.then(task, task);
  const settled = next.then(
    () => undefined,
    () => undefined,
  );
  tails.set(key, settled);
  // Drop the entry once idle so the map does not grow per ticket visited.
  void settled.then(() => {
    if (tails.get(key) === settled) tails.delete(key);
  });
  return next;
}

/** Test hook: is anything queued for `key`? */
export function hasPendingWrites(key: string): boolean {
  return tails.has(key);
}
