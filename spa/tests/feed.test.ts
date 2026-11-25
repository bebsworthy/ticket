// The SSE hook (TCK-0021 client half): the incremental frame parser, the
// fallback lifecycle (stream failure -> "paused" + poll refetch + retry,
// hello -> resume), and the journal's invalidation map — observed through
// the real queries cache (mounted entries refetch; the fetchers count).

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createSseParser, ProjectFeed } from "../src/events/feed.svelte.ts";
import { resetQueries, trackMounted, useQuery, projectKey } from "../src/state/queries.svelte.ts";
import { invalidate } from "../src/state/queries.svelte.ts";
import { sseStream } from "./helpers.ts";

beforeEach(() => {
  vi.useFakeTimers();
  resetQueries();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("createSseParser", () => {
  it("dispatches complete frames: named event, id, joined multi-line data", () => {
    const frames: Array<{ event: string; data: string; id?: string }> = [];
    const feed = createSseParser((frame) => frames.push(frame));
    feed("event: task\nid: 7\ndata: {\"type\":\"task\"}\n\n");
    expect(frames).toEqual([{ event: "task", data: '{"type":"task"}', id: "7" }]);
  });

  it("joins multi-line data with newlines and strips ONE leading space", () => {
    const frames: string[] = [];
    const feed = createSseParser((frame) => frames.push(frame.data));
    feed("data: line one\ndata:  line two\n\n");
    // The wire protocol strips exactly one space (SSE spec): the second
    // line's second leading space is DATA.
    expect(frames).toEqual(["line one\n line two"]);
  });

  it("normalizes CRLF and ignores comment lines (heartbeats)", () => {
    const frames: Array<{ event: string; id?: string }> = [];
    const feed = createSseParser((frame) => frames.push(frame));
    feed(": heartbeat\r\nid: 2\r\ndata: {}\r\n\r\n");
    expect(frames).toEqual([{ event: "message", id: "2", data: "{}" }]);
  });

  it("holds an incomplete trailing frame until its blank line arrives", () => {
    const frames: string[] = [];
    const feed = createSseParser((frame) => frames.push(frame.data));
    feed("data: half");
    expect(frames).toEqual([]);
    feed("\n\n");
    expect(frames).toEqual(["half"]);
  });

  it("delivers frames split across arbitrary chunk boundaries", () => {
    const frames: string[] = [];
    const feed = createSseParser((frame) => frames.push(frame.data));
    feed("event: gap\nda");
    feed("ta: {\"type\":\"gap\"}\n");
    feed("\n");
    expect(frames).toEqual(['{"type":"gap"}']);
  });
});

/** A mounted query whose fetcher counts calls (the invalidation probe). */
function probe(key: string, answerMs = 0): { calls: () => number } {
  let count = 0;
  const q = useQuery(key, async () => {
    count += 1;
    if (answerMs > 0) await new Promise((resolve) => setTimeout(resolve, answerMs));
    return { key, count };
  });
  trackMounted(q, true);
  return { calls: () => count };
}

function frame(event: string, payload: unknown, id?: number): string {
  const lines = [`event: ${event}`];
  if (id !== undefined) lines.push(`id: ${id}`);
  lines.push(`data: ${JSON.stringify(payload)}`);
  return `${lines.join("\n")}\n\n`;
}

describe("ProjectFeed: fallback lifecycle", () => {
  it("stream failure -> paused banner + poll refetch + retry", async () => {
    const tasks = probe("/api/tasks");
    expect(tasks.calls()).toBe(1); // initial mount fetch

    let streamFails = true;
    const feed = new ProjectFeed({
      fetchImpl: async () => {
        if (streamFails) throw new TypeError("connection refused");
        return sseStream([frame("hello", { type: "hello", project: "TCK", snapshot: "s", fallback: { poll_ms: 10_000 } }, 1)]);
      },
      pollMsDefault: 200,
      retryMs: 100,
    });
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(10);

    expect(feed.connected).toBe(false);
    expect(feed.paused).toBe(true); // the "live updates paused" banner state

    // One fallback poll cadence in: the visible query refetched.
    await vi.advanceTimersByTimeAsync(200);
    expect(tasks.calls()).toBe(2);

    // The stream retries: hello arrives -> banner clears, polling stops.
    streamFails = false;
    await vi.advanceTimersByTimeAsync(100);
    expect(feed.connected).toBe(true);
    expect(feed.paused).toBe(false);
    const after = tasks.calls();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(tasks.calls()).toBe(after); // no more polling while live
    feed.stop();
  });

  it("an ended stream is also a failure (the server never ends a live feed)", async () => {
    const feed = new ProjectFeed({
      fetchImpl: async () => sseStream([frame("hello", { type: "hello", fallback: { poll_ms: 50 } }, 0)], false),
      pollMsDefault: 50,
      retryMs: 10_000,
    });
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(feed.paused).toBe(true);
    feed.stop();
  });

  it("stop() tears everything down (no further polls, banner gone)", async () => {
    const tasks = probe("/api/tasks");
    const feed = new ProjectFeed({
      fetchImpl: async () => {
        throw new TypeError("down");
      },
      pollMsDefault: 100,
      retryMs: 60_000,
    });
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(10);
    feed.stop();
    expect(feed.paused).toBe(false);
    const calls = tasks.calls();
    await vi.advanceTimersByTimeAsync(1000);
    expect(tasks.calls()).toBe(calls);
  });
});

describe("ProjectFeed: events and the invalidation map", () => {
  it("gap frames refetch everything visible, whatever the reason", async () => {
    const tasks = probe("/api/tasks");
    const themes = probe("/api/themes");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("gap", { type: "gap", reason: "replay buffer does not reach Last-Event-ID" }),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(tasks.calls()).toBe(2);
    expect(themes.calls()).toBe(2);
    feed.stop();
  });

  it("task -> the board list AND the ticket family (prefix)", async () => {
    const board = probe("/api/tasks");
    const show = probe("/api/tasks/TCK-0001");
    const desc = probe("/api/tasks/TCK-0001/desc");
    const themes = probe("/api/themes");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "edit", id: "TCK-0001" }, 1),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(board.calls()).toBe(2);
    expect(show.calls()).toBe(2);
    expect(desc.calls()).toBe(2);
    expect(themes.calls()).toBe(1); // untouched
    feed.stop();
  });

  it("task and link -> the history timeline (TCK-0119); a comment leaves it", async () => {
    const timeline = probe("TCK|/api/history");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "updated", id: "TCK-0001" }, 1),
      frame("link", { type: "link", ticket: "TCK-0001" }, 2),
      frame("comment", { type: "comment", ticket: "TCK-0001" }, 3),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(timeline.calls()).toBe(3);
    feed.stop();
  });

  it("task -> the questions inbox too (TCK-7v8m: rows carry the ticket's title and excerpt)", async () => {
    const inbox = probe("TCK|/api/questions?status=open&status=answered");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "updated", id: "TCK-0001" }, 1),
      frame("comment", { type: "comment", ticket: "TCK-0001" }, 2),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(inbox.calls()).toBe(2); // the mount + the task event; the comment leaves it
    feed.stop();
  });

  it("task -> the ticket references (TCK-ag4w); a comment and a link leave them", async () => {
    const refs = probe("TCK|/api/refs");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "updated", id: "TCK-0001" }, 1),
      frame("comment", { type: "comment", ticket: "TCK-0001" }, 2),
      frame("link", { type: "link", ticket: "TCK-0001" }, 3),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(refs.calls()).toBe(2);
    feed.stop();
  });

  it("stream, task and link -> the streams (TCK-0138); a comment leaves it", async () => {
    const streams = probe("TCK|/api/streams");
    const themes = probe("/api/themes");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("stream", { type: "stream", kind: "changed" }, 1),
      frame("task", { type: "task", kind: "updated", id: "TCK-0001" }, 2),
      frame("link", { type: "link", ticket: "TCK-0001" }, 3),
      frame("comment", { type: "comment", ticket: "TCK-0001" }, 4),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(streams.calls()).toBe(4);
    expect(themes.calls()).toBe(1); // untouched
    feed.stop();
  });

  it("doc_comment -> the documents and their list (TCK-qg4r); a ticket's comment leaves them", async () => {
    const list = probe("TCK|/api/docs");
    const file = probe("TCK|/api/docs/file?path=a.md");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("doc_comment", { type: "doc_comment", kind: "changed" }, 1),
      frame("comment", { type: "comment", ticket: "TCK-0001" }, 2),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect([list.calls(), file.calls()]).toEqual([2, 2]);
    feed.stop();
  });

  it("task, comment, question and a mark -> the changes panel (TCK-sscm), a burst as one refetch", async () => {
    const changes = probe("TCK|/api/changes");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "updated", id: "TCK-0001" }, 1),
      frame("comment", { type: "comment", ticket: "TCK-0001" }, 2),
      frame("question", { type: "question", ticket: "TCK-0001" }, 3),
      frame("theme", { type: "theme" }, 4),
      frame("stream", { type: "stream", kind: "changed" }, 5),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    // The mount, the first event, and one for the two behind it.
    expect(changes.calls()).toBe(3);
    feed.stop();
    for (const type of ["comment", "question", "changes"]) {
      resetQueries();
      const alone = probe("TCK|/api/changes");
      const other = liveFeed([
        frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
        frame(type, { type, ticket: "TCK-0001" }, 1),
      ]);
      other.start("TCK");
      await vi.advanceTimersByTimeAsync(20);
      expect(alone.calls(), type).toBe(2);
      other.stop();
    }
  });

  it("what can be an entry of it -> the activity (TCK-9trw), a burst as one refetch", async () => {
    const hello = frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0);
    const calls = async (types: string[]): Promise<number> => {
      resetQueries();
      const activity = probe("TCK|/api/activity?kind=moved");
      const feed = liveFeed([hello, ...types.map((type, n) => frame(type, { type, ticket: "TCK-0001" }, n + 1))]);
      feed.start("TCK");
      await vi.advanceTimersByTimeAsync(20);
      feed.stop();
      return activity.calls();
    };
    for (const type of ["task", "comment", "question", "asset", "doc_comment", "changes"]) {
      expect(await calls([type]), type).toBe(2);
    }
    expect(await calls(["theme", "link", "stream"])).toBe(1);
    // The mount, the first event, and one for the two behind it.
    expect(await calls(["task", "comment", "asset"])).toBe(3);
  });

  it("what a query can ask about -> the queries (TCK-yj16), never the questions with them", async () => {
    const hello = frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0);
    for (const type of ["task", "comment", "question", "theme", "asset", "link", "stream", "changes", "doc_comment"]) {
      resetQueries();
      const query = probe("TCK|/api/query?q=is%3Aready&ids=1");
      const list = probe("TCK|/api/tasks?query=is%3Aready&status=open");
      const plain = probe("TCK|/api/tasks?status=open");
      const other = probe("TCK|/api/questions?status=open");
      const feed = liveFeed([hello, frame(type, { type, ticket: "TCK-0001" }, 1)]);
      feed.start("TCK");
      await vi.advanceTimersByTimeAsync(20);
      feed.stop();
      const asks = ["task", "comment", "question", "theme", "asset", "link"].includes(type);
      expect(query.calls(), type).toBe(asks ? 2 : 1);
      expect(list.calls(), type).toBe(asks ? 2 : 1);
      expect(plain.calls(), type).toBe(["task", "question", "link"].includes(type) ? 2 : 1);
      expect(other.calls(), type).toBe(["task", "question"].includes(type) ? 2 : 1);
    }
  });

  it("comment -> only that ticket's family", async () => {
    const show = probe("/api/tasks/TCK-0001");
    const other = probe("/api/tasks/TCK-0002");
    const board = probe("/api/tasks");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("comment", { type: "comment", kind: "add", ticket: "TCK-0001" }, 2),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(show.calls()).toBe(2);
    expect(other.calls()).toBe(1);
    expect(board.calls()).toBe(1);
    feed.stop();
  });

  it("question -> the ticket family, the board LISTS (badge counts ride the rows), the timeline and the streams (readiness), AND the /api/questions family (inbox + nav badge)", async () => {
    const show = probe("/api/tasks/TCK-0001");
    const otherShow = probe("/api/tasks/TCK-0002");
    const board = probe("/api/tasks");
    const openList = probe("/api/tasks?status=open");
    const closedList = probe("/api/tasks?status=closed&limit=100");
    const inbox = probe("/api/questions?status=open&status=answered");
    const navBadge = probe("/api/questions?status=open");
    const timeline = probe("/api/history");
    const streams = probe("/api/streams");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("question", { type: "question", kind: "answer", ticket: "TCK-0001" }, 2),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(show.calls()).toBe(2);
    expect(otherShow.calls()).toBe(1); // list-only edge: never the whole /api/tasks/<id> family
    // TCK-0097: open-question counts ride the list rows — every list key refetches.
    expect(board.calls()).toBe(2);
    expect(openList.calls()).toBe(2);
    expect(closedList.calls()).toBe(2);
    expect(inbox.calls()).toBe(2); // the project-wide inbox refetches
    expect(navBadge.calls()).toBe(2); // the nav's "Q N" open count too
    expect([timeline.calls(), streams.calls()]).toEqual([2, 2]); // TCK-p3gf
    feed.stop();
  });

  it("link -> the ticket family + the board lists (blocked indicators ride the rows)", async () => {
    const show = probe("/api/tasks/TCK-0001");
    const board = probe("/api/tasks");
    const openList = probe("/api/tasks?status=open");
    const themes = probe("/api/themes");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("link", { type: "link", kind: "add", ticket: "TCK-0001" }, 3),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    // Three show fetches: the exact `/api/tasks/TCK-0001` edge AND the
    // `/api/tasks` prefix edge both match that key (prefix bleed is the
    // map's documented behavior).
    expect(show.calls()).toBe(3);
    expect(board.calls()).toBe(2);
    expect(openList.calls()).toBe(2);
    expect(themes.calls()).toBe(1);
    feed.stop();
  });

  it("task -> the lists and families (a blocker closing changes another card's open-blocker count)", async () => {
    const board = probe("/api/tasks");
    const openList = probe("/api/tasks?status=open");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "move", id: "TCK-0001" }, 4),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(board.calls()).toBe(2);
    expect(openList.calls()).toBe(2);
    feed.stop();
  });

  it("task created -> the registry counts refetch too (the switcher rows, TCK-0053)", async () => {
    const board = probe("/api/tasks");
    const projects = probe("/api/projects");
    const health = probe("/api/health");
    const themes = probe("/api/themes");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "created", id: "TCK-0001" }, 5),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(board.calls()).toBe(2);
    // The switcher's registry rows carry per-project open counts; health
    // is global since TCK-nmah (no counts) and themes is unrelated.
    expect(projects.calls()).toBe(2);
    expect(health.calls()).toBe(1);
    expect(themes.calls()).toBe(1);
    feed.stop();
  });

  it("task updated (a status move closes or reopens) refetches the registry counts (TCK-590a)", async () => {
    const board = probe("/api/tasks");
    const projects = probe("/api/projects");
    const health = probe("/api/health");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "updated", id: "TCK-0001" }, 6),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(board.calls()).toBe(2);
    expect(projects.calls()).toBe(2);
    expect(health.calls()).toBe(1);
    feed.stop();
  });

  it("a burst of task events shares the registry counts' refetch: one in flight, one behind it", async () => {
    const projects = probe("/api/projects", 100);
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      ...[1, 2, 3, 4, 5, 6].map((n) => frame("task", { type: "task", kind: "updated", id: "TCK-0001" }, n)),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    // /api/projects opens every registered project's DB to count.
    expect(projects.calls()).toBe(2); // initial + the one in flight
    await vi.advanceTimersByTimeAsync(500);
    expect(projects.calls()).toBe(3); // + one for all that came meanwhile
    feed.stop();
  });

  it("task deleted/restored sweep the registry counts as well", async () => {
    const projects = probe("/api/projects");
    const health = probe("/api/health");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("task", { type: "task", kind: "deleted", id: "TCK-0001" }, 7),
      frame("task", { type: "task", kind: "restored", id: "TCK-0001" }, 8),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(projects.calls()).toBe(3); // initial + deleted + restored
    expect(health.calls()).toBe(1); // global, no counts (TCK-nmah)
    feed.stop();
  });

  it("theme -> the themes query", async () => {
    const themes = probe("/api/themes");
    const board = probe("/api/tasks");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      frame("theme", { type: "theme", kind: "add", id: "web-ui" }, 3),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(themes.calls()).toBe(2);
    expect(board.calls()).toBe(1);
    feed.stop();
  });

  it("sync -> the notice banner + everything visible refetches", async () => {
    const seen: string[] = [];
    const feed = new ProjectFeed({
      fetchImpl: async () =>
        sseStream([
          frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
          frame("sync", { type: "sync", summary: { conflicts: 2, missing: 1, extra: 0 } }, 4),
        ]),
      onEvent: (event) => seen.push(event.type),
    });
    const tasks = probe("/api/tasks");
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(feed.syncNotice).toEqual({ conflicts: 2, missing: 1, extra: 0 });
    expect(tasks.calls()).toBe(2);
    expect(seen).toEqual(["hello", "sync"]);
    feed.stop();
  });

  it("a malformed frame never kills the stream; later frames still land", async () => {
    const tasks = probe("/api/tasks");
    const feed = liveFeed([
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 0),
      "data: {not json\n\n",
      frame("task", { type: "task" }, 5),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(20);
    expect(feed.connected).toBe(true);
    expect(tasks.calls()).toBe(2);
    feed.stop();
  });
});

/** A feed over a held-open stream that already delivered `chunks`. */
function liveFeed(chunks: string[]): ProjectFeed {
  return new ProjectFeed({
    fetchImpl: async () => sseStream(chunks, true),
    pollMsDefault: 60_000,
    retryMs: 60_000,
  });
}

describe("queries cache: invalidation semantics", () => {
  it("prefix invalidate drops unmounted entries and refetches mounted ones", async () => {
    const mounted = probe("/api/tasks");
    let unmountedCalls = 0;
    const gone = useQuery("/api/tasks/TCK-0009", async () => {
      unmountedCalls += 1;
      return {};
    });
    expect(gone.mounted).toBe(false);
    expect(unmountedCalls).toBe(1);
    expect(mounted.calls()).toBe(1);

    invalidate("/api/tasks");
    await vi.advanceTimersByTimeAsync(5);
    expect(mounted.calls()).toBe(2);
    expect(unmountedCalls).toBe(1); // stale-dropped, not refetched

    // A remount creates a fresh entry and fetches again.
    useQuery("/api/tasks/TCK-0009", async () => {
      unmountedCalls += 1;
      return {};
    });
    expect(unmountedCalls).toBe(2);
  });

  it("project-scoped keys invalidate by their RESOURCE path (GATE-3 warm-switch hardening)", async () => {
    // projectKey prefixes the project code; SSE/local invalidation sites
    // keep naming plain paths — the scope is stripped before matching, so
    // one invalidate covers every project's entries.
    expect(projectKey("AAA", "/api/tasks?status=open")).toBe("AAA|/api/tasks?status=open");
    expect(projectKey(null, "/api/health")).toBe("/api/health");
    const a = probe(projectKey("AAA", "/api/tasks?status=open"));
    const b = probe(projectKey("BBB", "/api/tasks?status=open"));
    const wide = probe(projectKey("AAA", "/api/health"));
    invalidate("/api/tasks");
    await vi.advanceTimersByTimeAsync(5);
    expect(a.calls()).toBe(2); // scope-stripped prefix hit
    expect(b.calls()).toBe(2); // …for every project
    expect(wide.calls()).toBe(1); // unrelated path untouched
  });

  it("exact invalidate only hits the precise key (no prefix bleed)", async () => {
    const board = probe("/api/tasks");
    const show = probe("/api/tasks/TCK-0001");
    invalidate("/api/tasks/TCK-0001", true);
    await vi.advanceTimersByTimeAsync(5);
    expect(show.calls()).toBe(2); // the exact key
    expect(board.calls()).toBe(1); // the PREFIX key is untouched
  });
});

/** Flip `document.hidden` and announce it the way a tab switch does. */
function setHidden(hidden: boolean): void {
  Object.defineProperty(document, "hidden", { configurable: true, get: () => hidden });
  document.dispatchEvent(new Event("visibilitychange"));
}

/** A held stream that errors when its request aborts (as real fetch does),
 * recording each request's headers and signal. */
function abortableFeed(chunksFor: (call: number) => string[], options: { retryMs?: number; pollMsDefault?: number } = {}) {
  const requests: Array<{ url: string; headers: Record<string, string>; signal: AbortSignal }> = [];
  const feed = new ProjectFeed({
    fetchImpl: async (url, init) => {
      const signal = init!.signal as AbortSignal;
      requests.push({ url: String(url), headers: { ...(init!.headers as Record<string, string>) }, signal });
      const encoder = new TextEncoder();
      const chunks = chunksFor(requests.length);
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          for (const chunk of chunks) controller.enqueue(encoder.encode(chunk));
          signal.addEventListener("abort", () => controller.error(new DOMException("aborted", "AbortError")));
        },
      });
      return new Response(body, { status: 200, headers: { "content-type": "text/event-stream" } });
    },
    retryMs: options.retryMs ?? 60_000,
    pollMsDefault: options.pollMsDefault ?? 60_000,
  });
  return { feed, requests };
}

describe("ProjectFeed: hidden tabs release the connection (TCK-0114)", () => {
  afterEach(() => {
    setHidden(false);
  });

  it("hide aborts the stream without the failure path; show resumes after the last id", async () => {
    const { feed, requests } = abortableFeed(() => [
      frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 4),
      frame("task", { type: "task", kind: "edit", id: "TCK-0001" }, 5),
    ]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(10);
    expect(feed.connected).toBe(true);

    setHidden(true);
    await vi.advanceTimersByTimeAsync(10);
    expect(requests[0]!.signal.aborted).toBe(true);
    expect(feed.connected).toBe(false);
    expect(feed.paused).toBe(false); // a release, not an outage
    await vi.advanceTimersByTimeAsync(120_000);
    expect(requests).toHaveLength(1); // no retry while hidden

    setHidden(false);
    await vi.advanceTimersByTimeAsync(10);
    expect(requests).toHaveLength(2);
    expect(requests[1]!.headers["Last-Event-ID"]).toBe("5");
    expect(feed.connected).toBe(true);
    feed.stop();
  });

  it("a tab opened hidden connects only when shown, then refetches what is visible", async () => {
    const tasks = probe("/api/tasks");
    setHidden(true);
    const { feed, requests } = abortableFeed(() => [frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 1)]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(10);
    expect(requests).toHaveLength(0);

    setHidden(false);
    await vi.advanceTimersByTimeAsync(10);
    expect(requests).toHaveLength(1);
    expect(requests[0]!.headers["Last-Event-ID"]).toBeUndefined();
    expect(tasks.calls()).toBe(2); // no id to replay from -> refetch on hello
    feed.stop();
  });

  it("a paused (down) feed stops polling and retrying while hidden", async () => {
    const tasks = probe("/api/tasks");
    let calls = 0;
    const feed = new ProjectFeed({
      fetchImpl: async () => {
        calls += 1;
        throw new TypeError("down");
      },
      pollMsDefault: 100,
      retryMs: 100,
    });
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(10);
    expect(feed.paused).toBe(true);

    setHidden(true);
    const polled = tasks.calls();
    const tried = calls;
    await vi.advanceTimersByTimeAsync(1_000);
    expect(tasks.calls()).toBe(polled);
    expect(calls).toBe(tried);

    setHidden(false);
    await vi.advanceTimersByTimeAsync(10);
    expect(calls).toBe(tried + 1); // shown -> tries again at once
    feed.stop();
  });

  it("a project switch's aborted stream is not reported as an outage", async () => {
    const { feed, requests } = abortableFeed(() => [frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }, 1)]);
    feed.start("TCK");
    await vi.advanceTimersByTimeAsync(10);
    feed.start("KITE");
    await vi.advanceTimersByTimeAsync(10);
    expect(requests).toHaveLength(2);
    // TCK-nmah: the feed names its project in the path, with no header.
    expect(requests[0]!.url).toBe("/api/projects/TCK/events");
    expect(requests[1]!.url).toBe("/api/projects/KITE/events");
    expect(Object.keys(requests[1]!.headers).map((name) => name.toLowerCase())).not.toContain("x-ticket-project");
    expect(feed.paused).toBe(false);
    expect(feed.connected).toBe(true);
    await vi.advanceTimersByTimeAsync(120_000);
    expect(requests).toHaveLength(2); // no stray retry stream
    feed.stop();
  });
});
