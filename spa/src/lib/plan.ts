// The Plan view's pure helpers (TCK-0138, layout TCK-6bqf): the steps of
// unfinished work, the done block, the dependency and progress labels.
// The server computes every state; this module only arranges and words it.

import type { PlanData, PlanStream } from "../api/types.ts";

/** The view's layout: `steps[0]` is "Ready now" (every ready or active
 * stream), each later step the waiting streams one dependency layer
 * further out; `done` holds the finished streams, plan order. */
export interface PlanLayout {
  steps: PlanStream[][];
  done: PlanStream[];
}

/** Lay the plan out over the UNFINISHED work (TCK-6bqf). A waiting
 * stream's step is `1 + max(step of the streams it waits on)` — counted
 * over `waiting_on` (transitive, not done), so finished streams never
 * push work further down. Step 0 lists active streams first, then ready
 * ones with the most open tickets first; ties and later steps keep plan
 * order. */
export function planLayout(data: PlanData): PlanLayout {
  const byName = new Map(data.streams.map((stream) => [stream.name, stream]));
  const depth = new Map<string, number>();
  const stepOf = (stream: PlanStream, seen: Set<string>): number => {
    const known = depth.get(stream.name);
    if (known !== undefined) return known;
    let step = 0;
    if (stream.state === "waiting") {
      step = 1;
      seen.add(stream.name);
      for (const name of stream.waiting_on) {
        const upstream = byName.get(name);
        // The server's plan is acyclic; `seen` only guards a malformed payload.
        if (upstream === undefined || upstream.state === "done" || seen.has(name)) continue;
        step = Math.max(step, stepOf(upstream, seen) + 1);
      }
      seen.delete(stream.name);
    }
    depth.set(stream.name, step);
    return step;
  };

  const steps: PlanStream[][] = [];
  const done: PlanStream[] = [];
  for (const stream of data.streams) {
    if (stream.state === "done") {
      done.push(stream);
      continue;
    }
    const step = stepOf(stream, new Set());
    while (steps.length <= step) steps.push([]);
    steps[step]!.push(stream);
  }
  if (steps[0]) {
    const open = (stream: PlanStream) => stream.progress.total - stream.progress.done;
    const rank = (stream: PlanStream) => (stream.state === "active" ? 0 : 1);
    // Array.prototype.sort is stable: equal keys keep plan order.
    steps[0].sort((a, b) => rank(a) - rank(b) || open(b) - open(a));
  }
  return { steps: steps.filter((step) => step.length > 0), done };
}

/** A stream's own `after` list, each marked met when that stream is done. */
export function afterDeps(data: PlanData, stream: PlanStream): { name: string; met: boolean }[] {
  const state = new Map(data.streams.map((s) => [s.name, s.state]));
  return stream.after.map((name) => ({ name, met: state.get(name) === "done" }));
}

/** The unfinished streams that list this one in their `after`. */
export function unblocks(data: PlanData, stream: PlanStream): string[] {
  return data.streams
    .filter((other) => other.state !== "done" && other.after.includes(stream.name))
    .map((other) => other.name);
}

/** Whether the stream's current ticket is work to pick up now. */
export function startable(stream: PlanStream): boolean {
  return stream.state === "ready" || stream.state === "active";
}

/** `Waiting` · `Ready` · `Active` · `Done` (the `after` list names the deps). */
export function stateLabel(stream: PlanStream): string {
  switch (stream.state) {
    case "waiting":
      return "Waiting";
    case "ready":
      return "Ready";
    case "active":
      return "Active";
    case "done":
      return "Done";
  }
}

/** The state pill's tooltip: `Waiting on A, B` (transitive), else none. */
export function stateTitle(stream: PlanStream): string | undefined {
  return stream.state === "waiting" && stream.waiting_on.length > 0
    ? `Waiting on ${stream.waiting_on.join(", ")}`
    : undefined;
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

/** Tickets across the given streams. */
export function ticketCount(streams: PlanStream[]): number {
  return streams.reduce((sum, stream) => sum + stream.tickets.length, 0);
}
