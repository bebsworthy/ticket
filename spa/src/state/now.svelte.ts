// The current time for text that ages on screen (TCK-6whs): one timer for
// every reader, running only while something reads it.

import { createSubscriber } from "svelte/reactivity";

const TICK_MS = 30_000;

const subscribe = createSubscriber((update) => {
  const timer = setInterval(update, TICK_MS);
  return () => clearInterval(timer);
});

export function currentTime(): number {
  subscribe();
  return Date.now();
}
