// The Streams view's pure helpers (TCK-0138, layout TCK-6bqf): the steps of
// unfinished work, the done block, the dependency and progress labels.
// The server computes every state; this module only arranges and words it.

import type { StreamsData, TicketFacets, WorkStream, StreamTicket } from "../api/types.ts";
import { actorText } from "./actor.ts";
import { matchesFilters } from "./boardFilters.ts";
import { sharedFilterCount, type SharedFilters } from "./sharedFilters.ts";

/** The view's layout: `steps[0]` is "Ready now" (every ready or active
 * stream), each later step the waiting streams one dependency layer
 * further out; `done` holds the finished streams, in their order. */
export interface StreamsLayout {
  steps: WorkStream[][];
  done: WorkStream[];
}

/** Lay the streams out over the UNFINISHED work (TCK-6bqf). A waiting
 * stream's step is `1 + max(step of the streams it waits on)` — counted
 * over `waiting_on` (transitive, not done), so finished streams never
 * push work further down. Step 0 lists active streams first, then ready
 * ones with the most open tickets first; ties and later steps keep the
 * streams' order. */
export function streamsLayout(data: StreamsData): StreamsLayout {
  const byName = new Map(data.streams.map((stream) => [stream.name, stream]));
  const depth = new Map<string, number>();
  const stepOf = (stream: WorkStream, seen: Set<string>): number => {
    const known = depth.get(stream.name);
    if (known !== undefined) return known;
    let step = 0;
    if (stream.state === "waiting") {
      step = 1;
      seen.add(stream.name);
      for (const name of stream.waiting_on) {
        const upstream = byName.get(name);
        // The server's streams are acyclic; `seen` only guards a malformed payload.
        if (upstream === undefined || upstream.state === "done" || seen.has(name)) continue;
        step = Math.max(step, stepOf(upstream, seen) + 1);
      }
      seen.delete(stream.name);
    }
    depth.set(stream.name, step);
    return step;
  };

  const steps: WorkStream[][] = [];
  const done: WorkStream[] = [];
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
    const open = (stream: WorkStream) => stream.progress.total - stream.progress.done;
    const rank = (stream: WorkStream) => (stream.state === "active" ? 0 : 1);
    // Array.prototype.sort is stable: equal keys keep the streams' order.
    steps[0].sort((a, b) => rank(a) - rank(b) || open(b) - open(a));
  }
  return { steps: steps.filter((step) => step.length > 0), done };
}

/** A stream as the shared filters leave it: `stream` stays the whole one
 * (state, progress and order never change), `tickets` is what shows. */
export interface ShownStream {
  stream: WorkStream;
  tickets: StreamTicket[];
  hidden: number;
  /** The ticket marked "Next" is one of the hidden ones. */
  hidesNext: boolean;
}

export interface ShownStreams {
  /** `index` is the step's place among ALL of them: 0 is "Ready now". */
  steps: { index: number; streams: ShownStream[] }[];
  done: ShownStream[];
  noStream: TicketFacets[];
  /** The filters hide every ticket of the streams and of the side list. */
  nothing: boolean;
}

/** Hide what the shared filters do not match (TCK-rxzg): tickets, then the
 * streams with none left, then the steps with no stream. */
export function filterStreams(data: StreamsData, layout: StreamsLayout, filters: SharedFilters): ShownStreams {
  const active = sharedFilterCount(filters) > 0;
  const shown = (stream: WorkStream): ShownStream => {
    const tickets = active ? stream.tickets.filter((ticket) => matchesFilters(ticket, filters)) : stream.tickets;
    return {
      stream,
      tickets,
      hidden: stream.tickets.length - tickets.length,
      hidesNext:
        startable(stream) && stream.current !== null && !tickets.some((ticket) => ticket.id === stream.current),
    };
  };
  const keep = (streams: WorkStream[]) => streams.map(shown).filter((s) => !active || s.tickets.length > 0);
  const steps = layout.steps
    .map((step, index) => ({ index, streams: keep(step) }))
    .filter((step) => step.streams.length > 0);
  const done = keep(layout.done);
  const noStream = active ? data.no_stream.filter((ticket) => matchesFilters(ticket, filters)) : data.no_stream;
  return {
    steps,
    done,
    noStream,
    nothing: active && steps.length === 0 && done.length === 0 && noStream.length === 0,
  };
}

/** `3 hidden by filters[, including Next]`, or null. */
export function hiddenLabel(shown: ShownStream): string | null {
  if (shown.hidden === 0) return null;
  return `${shown.hidden} hidden by filters${shown.hidesNext ? ", including Next" : ""}`;
}

/** The releases all the tickets carry. */
export function streamsReleases(data: StreamsData): number[] {
  const all = [...data.streams.flatMap((stream) => stream.tickets), ...data.no_stream];
  return [...new Set(all.map((ticket) => ticket.release).filter((release) => release !== null))];
}

/** The title of a ticket the page knows. */
export function streamsTitle(data: StreamsData, id: string): string | null {
  const all = [...data.streams.flatMap((stream) => stream.tickets), ...data.no_stream];
  return all.find((ticket) => ticket.id === id)?.title ?? null;
}

/** A stream's own `after` list, each marked met when that stream is done. */
export function afterDeps(data: StreamsData, stream: WorkStream): { name: string; met: boolean }[] {
  const state = new Map(data.streams.map((s) => [s.name, s.state]));
  return stream.after.map((name) => ({ name, met: state.get(name) === "done" }));
}

/** The unfinished streams that list this one in their `after`. */
export function unblocks(data: StreamsData, stream: WorkStream): string[] {
  return data.streams
    .filter((other) => other.state !== "done" && other.after.includes(stream.name))
    .map((other) => other.name);
}

/** Where each ticket sits, and every stream's transitive `after`
 * set — what `shownBlockers` needs, computed once. */
export interface StreamsOrder {
  at: Map<string, { stream: string; index: number }>;
  upstream: Map<string, Set<string>>;
}

export function streamsOrder(data: StreamsData): StreamsOrder {
  const at: StreamsOrder["at"] = new Map();
  const after = new Map(data.streams.map((stream) => [stream.name, stream.after]));
  const upstream: StreamsOrder["upstream"] = new Map();
  for (const stream of data.streams) {
    stream.tickets.forEach((ticket, index) => at.set(ticket.id, { stream: stream.name, index }));
    const seen = new Set<string>();
    const queue = [...stream.after];
    for (let name = queue.pop(); name !== undefined; name = queue.pop()) {
      if (seen.has(name)) continue;
      seen.add(name);
      queue.push(...(after.get(name) ?? []));
    }
    upstream.set(stream.name, seen);
  }
  return { at, upstream };
}

/** The blockers a card shows (TCK-ecm6). */
export interface ShownBlockers {
  /** Blockers the streams do not put first (a gap in their order), grouped by
   * `where`: their stream, `later in this stream`, or `no stream`. */
  outOfOrder: { where: string; ids: string[] }[];
  /** Blockers the stream order implies (an earlier ticket of the stream, or
   * any ticket of a stream it comes after) — kept only where they matter
   * now: the ticket is `doing`, or is the current ticket of a ready/active
   * stream. Empty otherwise: the order already says it. */
  inOrder: string[];
}

export function shownBlockers(order: StreamsOrder, stream: WorkStream, ticket: StreamTicket): ShownBlockers {
  const shown: ShownBlockers = { outOfOrder: [], inOrder: [] };
  if (ticket.closed) return shown;
  const mine = order.at.get(ticket.id)?.index ?? 0;
  const upstream = order.upstream.get(stream.name);
  const live = ticket.status === "doing" || (startable(stream) && ticket.id === stream.current);
  const gap = (where: string, id: string) => {
    const group = shown.outOfOrder.find((g) => g.where === where);
    if (group) group.ids.push(id);
    else shown.outOfOrder.push({ where, ids: [id] });
  };
  for (const id of ticket.blocked_by) {
    const at = order.at.get(id);
    if (at === undefined) {
      gap("no stream", id);
    } else if (at.stream === stream.name ? at.index < mine : upstream?.has(at.stream)) {
      if (live) shown.inOrder.push(id);
    } else {
      gap(at.stream === stream.name ? "later in this stream" : at.stream, id);
    }
  }
  return shown;
}

/** Whether the stream's current ticket is work to pick up now. */
export function startable(stream: WorkStream): boolean {
  return stream.state === "ready" || stream.state === "active";
}

/** `Waiting` · `Ready` · `Active` · `Done` (the `after` list names the deps). */
export function stateLabel(stream: WorkStream): string {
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
export function stateTitle(stream: WorkStream): string | undefined {
  return stream.state === "waiting" && stream.waiting_on.length > 0
    ? `Waiting on ${stream.waiting_on.join(", ")}`
    : undefined;
}

/** `2/3 done`. */
export function progressLabel(stream: WorkStream): string {
  return `${stream.progress.done}/${stream.progress.total} done`;
}

/** Completed share in [0, 1] (an empty stream is complete). */
export function progressRatio(stream: WorkStream): number {
  const { done, total } = stream.progress;
  return total === 0 ? 1 : done / total;
}

/** Per-state counts, for the header summary. */
export function stateCounts(data: StreamsData): Record<WorkStream["state"], number> {
  const counts = { done: 0, active: 0, ready: 0, waiting: 0 };
  for (const stream of data.streams) counts[stream.state] += 1;
  return counts;
}

/** Shown tickets across the given streams. */
export function ticketCount(streams: ShownStream[]): number {
  return streams.reduce((sum, stream) => sum + stream.tickets.length, 0);
}

/** A stream's shown tickets as its card lists them (TCK-svpd): the open
 * ones, and the finished ones (done, canceled, deleted) that fold away;
 * each part keeps its order. */
export function foldTickets(tickets: StreamTicket[]): { open: StreamTicket[]; finished: StreamTicket[] } {
  return {
    open: tickets.filter((ticket) => !ticket.closed),
    finished: tickets.filter((ticket) => ticket.closed),
  };
}

/** The fold's line: `14 done · 1 canceled · 1 deleted`, zeros left out. */
export function finishedLabel(finished: StreamTicket[]): string {
  const counts = { done: 0, canceled: 0, deleted: 0 };
  for (const ticket of finished) {
    counts[ticket.deleted ? "deleted" : ticket.status === "canceled" ? "canceled" : "done"] += 1;
  }
  return Object.entries(counts)
    .filter(([, n]) => n > 0)
    .map(([word, n]) => `${n} ${word}`)
    .join(" · ");
}

/** Who a stream belongs to, said once on it (TCK-svpd): its claimant, else
 * the one assignee its tickets name — unless an open ticket is unassigned,
 * which the stream's line would wrongly cover. */
export function streamOwner(stream: WorkStream): { name: string; claimed: boolean } | null {
  if (stream.claimed_by) return { name: actorText(stream.claimed_by), claimed: true };
  if (stream.tickets.some((ticket) => !ticket.closed && !ticket.assignee)) return null;
  const names = new Set(stream.tickets.flatMap((ticket) => (ticket.assignee ? [actorText(ticket.assignee)] : [])));
  const [name] = names;
  return name !== undefined && names.size === 1 ? { name, claimed: false } : null;
}

/** `claimed by X` · `assignee: X`, or null when nobody owns the stream. */
export function ownerLabel(stream: WorkStream): string | null {
  const owner = streamOwner(stream);
  if (owner === null) return null;
  return `${owner.claimed ? "claimed by " : "assignee: "}${owner.name}`;
}

/** A ticket's assignee, when its stream does not already say it. */
export function shownAssignee(stream: WorkStream, ticket: StreamTicket): string | null {
  if (!ticket.assignee) return null;
  const name = actorText(ticket.assignee);
  return streamOwner(stream)?.name === name ? null : name;
}
