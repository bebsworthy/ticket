// The Plan view's pure helpers (TCK-0138): the waves as stream columns,
// the state and progress labels. The server computes every state; this
// module only arranges and words it.

import type { PlanData, PlanStream } from "../api/types.ts";

/** The streams grouped by wave, in the server's wave order (a name the
 * waves list does not resolve is skipped). */
export function waveColumns(data: PlanData): PlanStream[][] {
  const byName = new Map(data.streams.map((stream) => [stream.name, stream]));
  return data.waves
    .map((names) => names.map((name) => byName.get(name)).filter((s): s is PlanStream => s !== undefined))
    .filter((wave) => wave.length > 0);
}

/** `Waiting on A, B` · `Ready` · `Active` · `Done`. */
export function stateLabel(stream: PlanStream): string {
  switch (stream.state) {
    case "waiting":
      return stream.waiting_on.length > 0 ? `Waiting on ${stream.waiting_on.join(", ")}` : "Waiting";
    case "ready":
      return "Ready";
    case "active":
      return "Active";
    case "done":
      return "Done";
  }
}

/** `2/3 done`. */
export function progressLabel(stream: PlanStream): string {
  return `${stream.progress.done}/${stream.progress.total} done`;
}

/** Completed share in [0, 1] (an empty stream is complete). */
export function progressRatio(stream: PlanStream): number {
  const { done, total } = stream.progress;
  return total === 0 ? 1 : done / total;
}

/** Per-state counts, for the header summary. */
export function stateCounts(data: PlanData): Record<PlanStream["state"], number> {
  const counts = { done: 0, active: 0, ready: 0, waiting: 0 };
  for (const stream of data.streams) counts[stream.state] += 1;
  return counts;
}
