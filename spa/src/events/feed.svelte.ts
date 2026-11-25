// The SSE hook (TCK-0023 client half of the TCK-0021 contract): the
// per-project feed, and the global one behind `/q` (`GlobalFeed`, TCK-st5d).
//
// Wire contract (server/events.rs): `text/event-stream` with named events
// `hello | task | comment | question | theme | link | asset | stream | changes |
// doc_comment | sync | gap`, each
// `id:`-carrying JSON `data:` of IDENTITY (never content — refetch).
//
//   hello {"project","snapshot","fallback":{"poll_ms":10000}}
//   task/comment/question/theme/link/asset {"type","kind","id"?,"ticket"?,"rev"?}
//   stream {"type":"stream","kind":"changed"}       // TCK-0138, id-less
//   changes {"type":"changes","kind":"seen"}        // TCK-sscm, id-less
//   doc_comment {"type":"doc_comment","kind":"changed"}  // TCK-qg4r, id-less
//   sync {"type":"sync","summary":{"conflicts","missing","extra"}}
//   gap  {"type":"gap","missed"?,"reason"?}   // refetch everything visible
//
// Transport — LOGGED deviation: the event stream is read with `fetch` + a
// TextDecoder rather than `EventSource` (originally because EventSource
// could not send the old project header; since TCK-nmah the project is in
// the path, `/api/projects/<CODE>/events`, and fetch stays because it can
// send `Last-Event-ID` on a fresh connection and abort cleanly). The failure policy is the spec's
// EventSource policy verbatim: on connection failure show the "live
// updates paused" banner and poll-refetch every `fallback.poll_ms` (10 s)
// while retrying the event stream; a received `hello` clears the banner.
//
// Hidden tabs (TCK-0114): browsers cap HTTP/1.1 at 6 connections per host
// ACROSS tabs, and this event stream holds one forever — ~6 open tabs starved
// every other request. While `document.hidden` the feed releases its
// event stream (no polling either) and resumes with `Last-Event-ID` on show; the
// replay ring catches it up, an older id answers `gap`. A tab that never
// connected (opened in the background) refetches visible data on its
// first `hello` instead, since there is no id to resume from.
//
// Invalidation map (journal): task -> the ticket family + the board list
// + the ticket references (TCK-ag4w)
// + the registry counts (TCK-0053, TCK-590a: the switcher's /api/projects rows
// carry open-ticket counts, which a status move changes); comment -> the
// ticket family; question -> the ticket family + the board lists + the
// timeline and the streams (readiness, TCK-p3gf) + the
// /api/questions family (the project inbox and the nav's "Q N" open count,
// TCK-0027); theme -> themes; link -> the ticket family + board;
// sync -> banner + everything visible; gap -> everything visible; stream
// (TCK-0138) -> /api/streams, which task and link events also refresh (stream
// states and blockers derive from ticket status and links); task, comment,
// question and changes -> /api/changes (TCK-sscm); the same, asset and
// doc_comment -> /api/activity (TCK-9trw); doc_comment -> /api/docs (TCK-qg4r);
// task, comment, question, theme, asset and link -> /api/query (TCK-yj16: each
// is something a query asks about), and with it the lists a query narrows. Board
// badges (TCK-0097: open-question counts + blocker counts ride the
// `GET /api/tasks` ROWS — the per-card `/api/badges/<id>` show fetches
// are gone) refresh with the lists: question events add a LIST-only edge
// (`/api/tasks?…` + bare `/api/tasks` — never the whole `/api/tasks/<id>`
// family), link events already sweep the lists, and `task` events do too
// — which also covers a blocker closing, the one status move that DOES
// change another card's badge (its open-blocker count, TCK-0093).

import { projectApiPath } from "../api/envelope.ts";
import { invalidate, invalidateProject, refetchVisible } from "../state/queries.svelte.ts";

/** The board lists only (TCK-0097): `/api/tasks?…` keys plus the bare
 * `/api/tasks` key — not the `/api/tasks/<id>` families a plain prefix
 * sweep would also hit. */
export function invalidateTaskLists(): void {
  invalidate("/api/tasks", true);
  invalidate("/api/tasks?");
}

export interface HelloEvent {
  type: "hello";
  project: string;
  snapshot: string | null;
  fallback: { poll_ms: number; note?: string };
}

export interface ChangeEvent {
  type: "task" | "comment" | "question" | "theme" | "link" | "asset" | "stream" | "changes" | "doc_comment" | "sync";
  kind?: string;
  id?: string;
  ticket?: string;
  rev?: string;
  summary?: { conflicts: number; missing: number; extra: number };
}

export interface GapEvent {
  type: "gap";
  missed?: number;
  reason?: string;
}

export type SseEvent = HelloEvent | ChangeEvent | GapEvent;

export interface RawFrame {
  event: string;
  data: string;
  id?: string;
}

/**
 * Incremental SSE frame parser (pure — unit-tested directly). Normalizes
 * CRLF, ignores comment lines (`: heartbeat`), joins multi-line `data:`,
 * dispatches complete frames (blank-line separated).
 */
export function createSseParser(onFrame: (frame: RawFrame) => void): (chunk: string) => void {
  let buffer = "";
  return (chunk: string) => {
    buffer += chunk.replace(/\r\n/g, "\n");
    let boundary = buffer.indexOf("\n\n");
    while (boundary !== -1) {
      const raw = buffer.slice(0, boundary);
      buffer = buffer.slice(boundary + 2);
      let event = "message";
      let id: string | undefined;
      const dataLines: string[] = [];
      for (const line of raw.split("\n")) {
        if (line.startsWith(":")) continue;
        if (line.startsWith("event:")) event = line.slice(6).trim();
        else if (line.startsWith("id:")) id = line.slice(3).trim();
        else if (line.startsWith("data:")) dataLines.push(line.slice(5).replace(/^ /, ""));
      }
      if (dataLines.length > 0) onFrame({ event, data: dataLines.join("\n"), id });
      boundary = buffer.indexOf("\n\n");
    }
  };
}

export interface SyncNotice {
  conflicts: number;
  missing: number;
  extra: number;
}

export interface FeedOptions {
  fetchImpl?: typeof fetch;
  /** Fallback poll cadence before `hello` supplies one (contract: 10 s). */
  pollMsDefault?: number;
  /** Event stream retry delay after a failure (EventSource-like: seconds). */
  retryMs?: number;
  /** Extra project-feed observer (tests); invalidation still runs. */
  onEvent?: (event: SseEvent) => void;
}

const DEFAULT_POLL_MS = 10_000;
const DEFAULT_RETRY_MS = 3_000;

/** Invalidates one resource for a burst of events: one refetch in flight, at
 * most one more behind it. */
class SharedRefetch {
  private readonly prefix: string;
  private running = false;
  private again = false;

  constructor(prefix: string) {
    this.prefix = prefix;
  }

  run(): void {
    if (this.running) {
      this.again = true;
      return;
    }
    this.running = true;
    void invalidate(this.prefix).then(() => {
      this.running = false;
      if (!this.again) return;
      this.again = false;
      this.run();
    });
  }

  /** Drop the refetch waiting behind the one in flight. */
  cancel(): void {
    this.again = false;
  }
}

/** One SSE connection + its fallback lifecycle, shared by the project feed
 * and the global one: retry, the paused banner, polling, hidden tabs. */
abstract class EventFeed<Frame extends { type: string }> {
  connected = $state(false);
  /** The "live updates paused" banner state (fallback polling active). */
  paused = $state(false);

  private pollMs: number;
  private readonly retryMs: number;
  private readonly fetchImpl: typeof fetch;

  /** The event stream being followed (null = stopped). */
  private url: string | null = null;
  protected lastEventId: string | null = null;
  private aborted = false;
  private controller: AbortController | null = null;
  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  /** Released while hidden (TCK-0114); the visibility handler resumes it. */
  private suspended = false;
  /** Events may have been missed with no id to replay from: refetch on hello. */
  protected refetchOnHello = false;
  private readonly onVisibility = (): void => this.visibilityChanged();

  constructor(options: FeedOptions = {}) {
    // `fetch.bind(window)`: the detached native called as
    // `this.fetchImpl(...)` passes the feed instance as `this` —
    // an "Illegal invocation" TypeError in real browsers (jsdom's fetch
    // is not this-sensitive, which is why only e2e caught it — a
    // TCK-0023 latent bug, fixed here and logged).
    this.fetchImpl = options.fetchImpl ?? fetch.bind(window);
    this.pollMs = options.pollMsDefault ?? DEFAULT_POLL_MS;
    this.retryMs = options.retryMs ?? DEFAULT_RETRY_MS;
  }

  /** A `hello` arrived (the banner is already cleared). */
  protected abstract hello(event: Frame): void;
  /** Any other event. */
  protected abstract event(event: Frame): void;

  /** Follow `url` (another url restarts the event stream). */
  protected open(url: string): void {
    if (this.url === url && !this.aborted) return;
    this.stopStream();
    this.aborted = false;
    this.url = url;
    this.lastEventId = null;
    this.refetchOnHello = false;
    document.addEventListener("visibilitychange", this.onVisibility);
    if (document.hidden) {
      this.suspended = true;
      this.refetchOnHello = true;
      return;
    }
    this.suspended = false;
    void this.connect();
  }

  /** Stop everything (component teardown). */
  stop(): void {
    this.stopStream();
    document.removeEventListener("visibilitychange", this.onVisibility);
    this.aborted = true;
    this.suspended = false;
    this.url = null;
    this.connected = false;
    this.paused = false;
  }

  /** Hide -> release the connection; show -> resume after `lastEventId`. */
  private visibilityChanged(): void {
    if (this.url === null || this.aborted) return;
    if (document.hidden) {
      if (this.suspended) return;
      this.suspended = true;
      this.stopStream();
      // Resuming re-decides the banner; a hidden tab shows none.
      this.paused = false;
      if (this.lastEventId === null) this.refetchOnHello = true;
    } else if (this.suspended) {
      this.suspended = false;
      void this.connect();
    }
  }

  private stopStream(): void {
    this.controller?.abort();
    this.controller = null;
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    this.stopPolling();
    this.connected = false;
  }

  private async connect(): Promise<void> {
    const url = this.url;
    if (url === null || this.aborted) return;
    const controller = new AbortController();
    this.controller = controller;
    const headers: Record<string, string> = {};
    if (this.lastEventId !== null) headers["Last-Event-ID"] = this.lastEventId;
    try {
      const response = await this.fetchImpl(url, { headers, signal: controller.signal });
      if (!response.ok || !response.body) throw new Error(`events stream unavailable (${response.status})`);
      this.connected = true;
      const parser = createSseParser((frame) => this.handleFrame(frame));
      const reader = (response.body as ReadableStream<Uint8Array>).getReader();
      const decoder = new TextDecoder();
      // Read until the server ends the event stream or abort tears it down; an
      // orderly end is still a failure to the client (the server never
      // ends a live event stream outside shutdown) -> fallback + retry.
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        parser(decoder.decode(value, { stream: true }));
      }
      throw new Error("events stream ended");
    } catch {
      // A deliberate abort (stop, project switch, hidden tab) is not a
      // failure: this connection's own signal says so, whatever `aborted`
      // reads by now (a switch has already reset it for the next event stream).
      if (controller.signal.aborted || this.aborted) return;
      this.onFailure();
    }
  }

  /** The failure policy: banner + poll-refetch + retry the event stream. */
  private onFailure(): void {
    this.connected = false;
    this.paused = true;
    this.startPolling();
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      void this.connect();
    }, this.retryMs);
  }

  private startPolling(): void {
    if (this.pollTimer !== null) return;
    this.pollTimer = setInterval(() => refetchVisible(), this.pollMs);
  }

  private stopPolling(): void {
    if (this.pollTimer !== null) clearInterval(this.pollTimer);
    this.pollTimer = null;
  }

  private handleFrame(frame: RawFrame): void {
    if (frame.id) this.lastEventId = frame.id;
    let parsed: Frame | null = null;
    try {
      parsed = JSON.parse(frame.data) as Frame;
    } catch {
      return; // A malformed frame never kills the event stream.
    }
    if (parsed.type === "hello") {
      // A live hello (re)confirms the event stream: clear the fallback banner.
      this.pollMs = (parsed as { fallback?: { poll_ms?: number } }).fallback?.poll_ms ?? this.pollMs;
      this.paused = false;
      this.stopPolling();
      this.hello(parsed);
      return;
    }
    this.event(parsed);
  }
}

/** One project's change feed. */
export class ProjectFeed extends EventFeed<SseEvent> {
  /** The last sync event's summary (App banner), null until one arrives. */
  syncNotice = $state<SyncNotice | null>(null);

  private readonly projects = new SharedRefetch("/api/projects");
  private readonly changes = new SharedRefetch("/api/changes");
  private readonly activity = new SharedRefetch("/api/activity");
  private readonly query = new SharedRefetch("/api/query");
  private readonly queryLists = new SharedRefetch("/api/tasks?query=");
  private readonly onEvent?: (event: SseEvent) => void;
  // Live-view observers (TCK-0025: the editor's external-change etiquette
  // needs the raw identity events for the open ticket, which invalidation
  // alone cannot distinguish from the view's own writes). Invalidation
  // still runs for every listener.
  private readonly listeners = new Set<(event: SseEvent) => void>();

  constructor(options: FeedOptions = {}) {
    super(options);
    this.onEvent = options.onEvent;
  }

  /** Subscribe to `code`'s feed (switching projects restarts the event stream). */
  start(code: string): void {
    this.open(projectApiPath("/api/events", code));
  }

  /** Observe this feed's events; the return value unsubscribes. */
  subscribe(listener: (event: SseEvent) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private notify(event: SseEvent): void {
    this.onEvent?.(event);
    for (const listener of this.listeners) listener(event);
  }

  protected hello(event: SseEvent): void {
    if (this.refetchOnHello) {
      this.refetchOnHello = false;
      refetchVisible();
    }
    this.notify(event);
  }

  protected event(event: SseEvent): void {
    this.notify(event);
    if (event.type === "hello") return;
    if (event.type === "gap") {
      refetchVisible();
      return;
    }
    this.applyInvalidation(event);
  }

  /** The journal's invalidation map (see module docs). */
  private applyInvalidation(event: ChangeEvent): void {
    switch (event.type) {
      case "task":
        // The board counts AND the ticket family (mounted-only refetch).
        invalidate("/api/tasks");
        // TCK-0119: the history timeline (every status move lands there).
        invalidate("/api/history");
        // TCK-ag4w: a ticket reference shows the ticket's title and status.
        invalidate("/api/refs");
        // TCK-0138: stream states derive from ticket status.
        invalidate("/api/streams");
        // TCK-7v8m: inbox rows and the question page carry the ticket's
        // title, status, theme and description excerpt.
        invalidate("/api/questions");
        // Project counts (TCK-0053): the switcher's registry rows carry each
        // project's open tickets (TCK-590a), so a status move changes them
        // too, and its event says only "updated". /api/projects opens every
        // registered project's DB to count: a burst of events shares it.
        this.projects.run();
        this.changes.run();
        this.activity.run();
        this.query.run();
        break;
      case "comment":
      case "question":
        if (event.ticket) invalidate(`/api/tasks/${event.ticket}`);
        if (event.type === "comment") this.queryLists.run();
        // Badges: open-question counts ride the board's list rows
        // (TCK-0097); comment events never touch them (comments are not
        // questions).
        if (event.type === "question" && event.ticket) {
          invalidateTaskLists();
          // TCK-p3gf: a blocking question holds its ticket back.
          invalidate("/api/history");
          invalidate("/api/streams");
          // The Q&A surfaces (TCK-0027): the project-wide inbox + the nav's
          // "Q N" badge ride the /api/questions family (prefix covers both
          // status modes).
          invalidate("/api/questions");
        }
        this.changes.run();
        this.activity.run();
        this.query.run();
        break;
      case "changes":
        this.changes.run();
        this.activity.run();
        break;
      case "theme":
        invalidate("/api/themes");
        this.query.run();
        this.queryLists.run();
        break;
      case "asset":
        // TCK-0088: the assets array rides the task show payload — the
        // family invalidation refreshes the panel (and the description's
        // rewritten asset images) without a dedicated query.
        if (event.ticket) invalidate(`/api/tasks/${event.ticket}`);
        this.activity.run();
        this.query.run();
        this.queryLists.run();
        break;
      case "link":
        if (event.ticket) invalidate(`/api/tasks/${event.ticket}`);
        // The lists (and with them the blocked indicators, TCK-0097).
        invalidate("/api/tasks");
        // TCK-0119: the timeline's parent filter/grouping rides links.
        invalidate("/api/history");
        // TCK-0138: the streams' blocked-by markers.
        invalidate("/api/streams");
        this.query.run();
        break;
      case "stream":
        invalidate("/api/streams");
        break;
      case "doc_comment":
        invalidate("/api/docs");
        this.activity.run();
        break;
      case "sync":
        this.syncNotice = event.summary ?? { conflicts: 0, missing: 0, extra: 0 };
        refetchVisible();
        break;
    }
  }
}

/** A frame of the global feed, `GET /api/events` (TCK-st5d). */
export type GlobalEvent =
  | { type: "hello"; fallback?: { poll_ms: number } }
  | { type: "project"; project: string; kind?: string }
  | { type: "projects"; kind?: string }
  | GapEvent;

/**
 * Every project's change feed (TCK-st5d), open on `/q` only. It says which
 * project changed, not what, and its events carry no ids: nothing replays,
 * so every `hello` refetches. While it is open no project feed is, so a
 * `project` event also drops what the cache holds of that project, and a
 * gap or a reconnect drops everything not on screen.
 */
export class GlobalFeed extends EventFeed<GlobalEvent> {
  private greeted = false;
  private readonly questions = new SharedRefetch("/api/questions");

  start(): void {
    this.open("/api/events");
  }

  override stop(): void {
    super.stop();
    this.greeted = false;
    this.questions.cancel();
  }

  protected hello(): void {
    if (this.greeted) invalidate("");
    else refetchVisible(true);
    this.greeted = true;
  }

  protected event(event: GlobalEvent): void {
    switch (event.type) {
      case "gap":
        invalidate("");
        break;
      case "project":
        invalidateProject(event.project);
        this.questions.run();
        break;
      case "projects":
        invalidate("/api/projects");
        this.questions.run();
        break;
    }
  }
}
