// The cross-project inbox (TCK-st5d), over the whole App on `/q`: rows keyed
// by project + qid (two projects share `q-000045`), every write to the row's
// own project, the filter chips, undo after navigation, the global feed and
// the unreadable-project line. One project's inbox: questions.test.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { allQuestions, questionApprove } from "../src/api/questions.ts";
import { closePalette, palette } from "../src/lib/palette.svelte.ts";
import { findQuestion, questionKey } from "../src/lib/questionKey.ts";
import { draftKey, questionDrafts } from "../src/lib/questionDrafts.svelte.ts";
import { ADVANCE_MS } from "../src/lib/questionWalk.ts";
import { parseRoute, router } from "../src/lib/router.svelte.ts";
import { undo } from "../src/lib/undo.svelte.ts";
import { invalidate, resetQueries, trackMounted, useQuery } from "../src/state/queries.svelte.ts";
import type { ErrorBody, GlobalInboxRow } from "../src/api/types.ts";
import { envelopeError, mountInto, navigate, ok, openMenu, settled } from "./helpers.ts";

function row(project: string, id: string, patch: Partial<GlobalInboxRow> = {}): GlobalInboxRow {
  return {
    project,
    id,
    ticket: `${project}-0001`,
    ticket_title: `${project} host`,
    ticket_status: "todo",
    ticket_deleted: false,
    date: "2026-11-20T10:00:00Z",
    status: "open",
    question: `${project} asks ${id}?`,
    context: "ctx",
    suggestions: [
      { text: "first", approved: false },
      { text: "second", approved: false },
    ],
    answer: null,
    ...patch,
  };
}

/** A fake `ticket serve` over several projects. Writes change the rows. */
function fakeServer(rows: GlobalInboxRow[], codes = ["TCK", "ALP"]) {
  const server = {
    rows,
    codes,
    errors: {} as Record<string, ErrorBody>,
    served: null as string | null,
    /** Every request line, verbatim. */
    calls: [] as string[],
    /** The open streams: `/api/events` and the project ones. */
    streams: [] as Array<{ path: string; open: boolean; send(event: object): void; end(): void }>,
    /** Answer a path yourself (null = the fake's answer). */
    override: null as null | ((method: string, path: string) => Response | Promise<Response> | null),
  };
  const ofProject = (code: string) => server.rows.filter((r) => r.project === code);
  const list = (of: GlobalInboxRow[], url: URL) => {
    const wanted = url.searchParams.getAll("status");
    return of.filter((r) => wanted.length === 0 || wanted.includes(r.status));
  };
  function stream(path: string, signal: AbortSignal | null | undefined): Response {
    let controller!: ReadableStreamDefaultController<Uint8Array>;
    const body = new ReadableStream<Uint8Array>({ start: (c) => void (controller = c) });
    const handle = {
      path,
      open: true,
      send: (event: object) =>
        controller.enqueue(
          new TextEncoder().encode(`event: ${(event as { type: string }).type}\ndata: ${JSON.stringify(event)}\n\n`),
        ),
      end: () => {
        handle.open = false;
        controller.close();
      },
    };
    signal?.addEventListener("abort", () => {
      handle.open = false;
      controller.error(new DOMException("aborted", "AbortError"));
    });
    server.streams.push(handle);
    return new Response(body, { status: 200 });
  }
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      const url = new URL(String(input), "http://spa.local");
      const method = init?.method ?? "GET";
      const path = url.pathname;
      if (path.endsWith("/events")) return stream(path, init?.signal);
      server.calls.push(`${method} ${path}${url.search}`);
      const answer = server.override?.(method, path);
      if (answer) return answer;
      if (path === "/api/questions") {
        const projects = server.codes.map((shortcode) => {
          const error = server.errors[shortcode] ?? null;
          const open = ofProject(shortcode).filter((r) => r.status === "open");
          return {
            shortcode,
            open: error ? null : open.length,
            doing: error ? null : 0,
            to_decide: error ? null : open.filter((r) => !r.clarify).length,
            error,
          };
        });
        const of = list(
          server.rows.filter((r) => server.codes.includes(r.project) && !server.errors[r.project]),
          url,
        );
        return ok({ projects, rows: of, total: of.length, shown: of.length });
      }
      if (path === "/api/projects") {
        return ok(server.codes.map((shortcode) => ({ shortcode, root: `/${shortcode}`, tickets: 1, open_tickets: 1 })));
      }
      if (path === "/api/health") return ok({ status: "ok", served: server.served });
      const inProject = /^\/api\/projects\/([^/]+)\/(.*)$/.exec(path);
      if (inProject) {
        const [, code, rest] = inProject as unknown as [string, string, string];
        if (rest === "questions") {
          const of = list(ofProject(code), url);
          return ok({ rows: of, total: of.length, shown: of.length });
        }
        const write = /^tasks\/([^/]+)\/questions\/([^/]+)\/(approve|answer|clarify)(?:\/(\d+))?$/.exec(rest);
        const at = write ? server.rows.findIndex((r) => r.project === code && r.ticket === write[1] && r.id === write[2]) : -1;
        if (write && at !== -1) {
          const now = server.rows[at]!;
          const body = init?.body ? (JSON.parse(String(init.body)) as { suggestion?: number; text?: string }) : {};
          const next: GlobalInboxRow = { ...now };
          if (write[3] === "approve") {
            const n = method === "DELETE" ? Number(write[4] ?? 0) : body.suggestion;
            next.suggestions = now.suggestions.map((s, i) =>
              i + 1 === n || n === 0 ? { ...s, approved: method !== "DELETE" } : s,
            );
          } else if (write[3] === "answer") {
            next.answer = method === "DELETE" ? null : { text: body.text!, date: "2026-11-21T10:00:00Z" };
          }
          next.status = next.answer !== null || next.suggestions.some((s) => s.approved) ? "answered" : "open";
          server.rows = server.rows.map((r, i) => (i === at ? next : r));
          return ok(next);
        }
      }
      return envelopeError(404, "not_found", `unrouted ${method} ${path}`);
    }),
  );
  return server;
}

const SHARED = () => [
  row("TCK", "q-000045"),
  row("ALP", "q-000045", { date: "2026-11-20T11:00:00Z" }),
  row("TCK", "q-000046", { ticket: "TCK-0002", ticket_title: "Another", date: "2026-11-20T12:00:00Z" }),
];

let cleanup: Array<() => void> = [];

beforeEach(() => {
  resetQueries();
  undo.dismiss();
  localStorage.clear();
  for (const key of Object.keys(questionDrafts)) delete questionDrafts[key];
});

afterEach(() => {
  closePalette();
  flushSync();
  for (const destroy of cleanup) destroy();
  cleanup = [];
  undo.dismiss();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  resetQueries();
  navigate("/");
});

function open(path: string): void {
  navigate(path);
  cleanup.push(mountInto(App, {}).destroy);
}

function go(path: string): void {
  router.go(path);
  flushSync();
}

const one = (testid: string) => document.querySelector<HTMLElement>(`[data-testid="${testid}"]`);
const all = (testid: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${testid}"]`)];
const inboxRow = (project: string, qid: string) =>
  document.querySelector<HTMLElement>(`[data-testid="inbox-row"][data-project="${project}"][data-qid="${qid}"]`);
const current = () =>
  all("inbox-row")
    .filter((el) => el.getAttribute("aria-current") === "true")
    .map((el) => `${el.dataset.project}.${el.dataset.qid}`);
const chip = (project: string) =>
  document.querySelector<HTMLElement>(`[data-testid="inbox-project-chip"][data-project="${project}"]`);
const text = (el: Element | null) => el?.textContent?.replace(/\s+/g, " ").trim();
const writes = (calls: string[]) => calls.filter((call) => !call.startsWith("GET "));
const globalReads = (calls: string[]) => calls.filter((call) => call.startsWith("GET /api/questions?"));

function press(key: string): void {
  document.body.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
  flushSync();
}

function click(el: HTMLElement | null | undefined): void {
  if (!el) throw new Error("nothing to click");
  el.click();
  flushSync();
}

async function openInbox(path = "/q", count = 3): Promise<void> {
  open(path);
  await settled(() => expect(all("inbox-row")).toHaveLength(count));
}

function decide(n: number): void {
  click(all("q-option")[n - 1]);
  click(one("q-decide"));
}

describe("the route", () => {
  it("is exactly /q; a project's own inbox and question pages are unchanged", () => {
    expect(parseRoute("/q")).toEqual({ name: "inbox" });
    expect(parseRoute("/q/")).toEqual({ name: "inbox" });
    expect(parseRoute("/TCK/q")).toEqual({ name: "questions", code: "TCK" });
    expect(parseRoute("/TCK/q/q-000045")).toEqual({ name: "question", code: "TCK", qid: "q-000045" });
    expect(parseRoute("/QQ")).toEqual({ name: "board", code: "QQ" });
    // No project is called `q` (shortcodes have two characters), so nothing
    // below it is one either.
    expect(parseRoute("/q/q-000045")).toEqual({ name: "notfound", path: "/q/q-000045", code: null });
    expect(parseRoute("/q/t/q-1")).toEqual({ name: "notfound", path: "/q/t/q-1", code: null });
  });

  it("reads the global route verbatim and writes to the project it is told", async () => {
    navigate("/ALP"); // the active route's project must not matter
    const server = fakeServer(SHARED());
    await allQuestions(["open", "answered"]);
    await questionApprove("TCK", "TCK-0001", "q-000045", 1);
    expect(server.calls).toEqual([
      "GET /api/questions?status=open&status=answered",
      "POST /api/projects/TCK/tasks/TCK-0001/questions/q-000045/approve",
    ]);
  });

  it("shows no project tabs and makes no project request", async () => {
    const server = fakeServer(SHARED());
    await openInbox();
    expect(one("nav-board")).toBeNull();
    expect(one("nav-new-ticket")).toBeNull();
    expect(text(one("project-switcher"))).toContain("All questions");
    expect(all("inbox-group").map(text)).toEqual([
      "TCK · TCK-0001 TCK host",
      "ALP · ALP-0001 ALP host",
      "TCK · TCK-0002 Another",
    ]);
    expect(server.calls.filter((call) => call.includes("/api/projects/"))).toEqual([]);
  });
});

describe("keyed by project + qid", () => {
  it("selects one of two rows that share a qid, and names it in the URL", async () => {
    fakeServer(SHARED());
    await openInbox();
    expect(current()).toEqual(["TCK.q-000045"]);
    expect(location.search).toBe("");
    press("j");
    expect(current()).toEqual(["ALP.q-000045"]);
    expect(text(one("q-question"))).toBe("ALP asks q-000045?");
    expect(location.search).toBe("?q=ALP.q-000045");
    expect(text(one("q-nav-pos"))).toBe("2 of 3");
    press("k");
    expect(current()).toEqual(["TCK.q-000045"]);
  });

  it("?q= takes the qualified form, a bare qid, and a legacy id", async () => {
    const rows = [...SHARED(), row("ALP", "q-k3v9", { was: "q-000007" })];
    expect(findQuestion("ALP.q-000045", rows)?.project).toBe("ALP");
    expect(findQuestion("q-000045", rows)?.project).toBe("TCK"); // the first
    expect(findQuestion("ALP.q-000007", rows)?.id).toBe("q-k3v9");
    expect(findQuestion("TCK.q-000007", rows)).toBeUndefined();
    expect(findQuestion(null, rows)).toBeUndefined();
    fakeServer(SHARED());
    await openInbox("/q?q=ALP.q-000045");
    expect(current()).toEqual(["ALP.q-000045"]);
  });

  it("writes to the row's project, strikes that row only, and walks on", async () => {
    const server = fakeServer(SHARED());
    await openInbox("/q?q=ALP.q-000045");
    decide(2);
    await settled(() => expect(inboxRow("ALP", "q-000045")?.dataset.done).toBe("true"));
    expect(writes(server.calls)).toEqual(["POST /api/projects/ALP/tasks/ALP-0001/questions/q-000045/approve"]);
    expect(inboxRow("TCK", "q-000045")?.dataset.done).toBeUndefined();
    expect(server.rows.map((r) => `${r.project} ${r.status}`)).toEqual(["TCK open", "ALP answered", "TCK open"]);
    await settled(() => expect(current()).toEqual(["TCK.q-000046"]));
    expect(text(one("inbox-tab-decide"))).toBe("To decide 2");
  });

  it("drafts are per project, and survive moving between them", async () => {
    fakeServer(SHARED());
    await openInbox();
    press("a");
    const type = (value: string) => {
      const box = one("q-box-text") as HTMLTextAreaElement;
      box.value = value;
      box.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    type("for TCK");
    click(inboxRow("ALP", "q-000045"));
    expect(one("q-box-text")).toBeNull(); // another question: its own box state
    press("a");
    expect((one("q-box-text") as HTMLTextAreaElement).value).toBe("");
    type("for ALP");
    expect(questionDrafts).toEqual({
      [draftKey("TCK", "q-000045", "answer")]: "for TCK",
      [draftKey("ALP", "q-000045", "answer")]: "for ALP",
    });
    click(inboxRow("TCK", "q-000045"));
    press("a");
    expect((one("q-box-text") as HTMLTextAreaElement).value).toBe("for TCK");
  });

  it("a write that lands after the panel moved on stays with its own question", async () => {
    const server = fakeServer(SHARED());
    await openInbox();
    let release!: () => void;
    let refetch!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    const list = new Promise<void>((resolve) => (refetch = resolve));
    server.override = (method, path) => {
      if (method === "POST") {
        return held.then(() => {
          server.rows = server.rows.map((r) => (r === server.rows[0] ? { ...r, status: "answered" } : r));
          return ok(server.rows[0]);
        });
      }
      // The refetch behind it waits: until then only the write's own answer
      // could change what the panel shows.
      return path === "/api/questions" ? list.then(() => envelopeError(503, "busy", "later")) : null;
    };
    decide(1);
    click(inboxRow("ALP", "q-000045")); // the same qid, mid-write
    release();
    await settled(() => expect(undo.current).not.toBeNull());
    expect(undo.current).toMatchObject({ project: "TCK", ticket: "TCK-0001", qid: "q-000045" });
    expect(text(one("q-question"))).toBe("ALP asks q-000045?");
    expect(one("decision-panel")?.dataset.status).toBe("open");
    server.override = null;
    refetch();
    await invalidate("/api/questions");
    await settled(() => expect(inboxRow("TCK", "q-000045")?.dataset.done).toBe("true"));
    expect(inboxRow("ALP", "q-000045")?.dataset.done).toBeUndefined();
    expect(one("decision-panel")?.dataset.status).toBe("open");
    // Its advance does not pull the selection away either.
    await new Promise((resolve) => setTimeout(resolve, ADVANCE_MS + 50));
    expect(current()).toEqual(["ALP.q-000045"]);
  });

  it("a write that fails after the panel moved on shows its error on the way back", async () => {
    const server = fakeServer(SHARED());
    await openInbox();
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    server.override = (method) =>
      method === "POST" ? held.then(() => envelopeError(422, "invalid", "question q-000045 is resolved")) : null;
    decide(1);
    click(inboxRow("ALP", "q-000045"));
    const option = () => all("q-option")[0]!;
    expect(option().getAttribute("aria-disabled")).toBe("true"); // still writing
    release();
    await settled(() => expect(option().getAttribute("aria-disabled")).toBeNull());
    expect(one("q-error")).toBeNull(); // not this question's
    click(inboxRow("TCK", "q-000045"));
    expect(text(one("q-error"))).toBe("question q-000045 is resolved");
    expect(undo.current).toBeNull();
  });

  it("links and Open ticket go to the row's project", async () => {
    fakeServer(SHARED());
    await openInbox("/q?q=ALP.q-000045");
    expect(all("inbox-group-link").map((el) => el.getAttribute("href"))).toEqual([
      "/TCK/t/TCK-0001",
      "/ALP/t/ALP-0001",
      "/TCK/t/TCK-0002",
    ]);
    expect(one("q-ticket-id")?.getAttribute("href")).toBe("/ALP/t/ALP-0001");
    press("o");
    expect(location.pathname).toBe("/ALP/t/ALP-0001");
  });

  it("asset references resolve in the row's project, one list per ticket", async () => {
    const server = fakeServer([
      row("TCK", "q-000045", { context: "![a](assets/a.png)" }),
      row("ALP", "q-000045", { context: "![a](assets/a.png)" }),
    ]);
    server.override = (method, path) => {
      const match = /^\/api\/projects\/(\w+)\/tasks\/([\w-]+)\/assets$/.exec(path);
      const asset = { id: `a-${match?.[1]}`, filename: "a.png", sha256: "0".repeat(64), former_names: [] };
      return match ? ok({ assets: [asset] }) : null;
    };
    await openInbox("/q?q=ALP.q-000045", 2);
    await settled(() =>
      expect(document.querySelector('[data-testid="q-context"] img')?.getAttribute("src")).toBe(
        "/api/projects/ALP/tasks/ALP-0001/assets/a-ALP?v=00000000",
      ),
    );
    expect(server.calls.filter((call) => call.endsWith("/assets")).sort()).toEqual([
      "GET /api/projects/ALP/tasks/ALP-0001/assets",
      "GET /api/projects/TCK/tasks/TCK-0001/assets",
    ]);
  });
});

describe("the project filter", () => {
  it("chips count the tab's rows; a press filters the list, the tabs and the URL", async () => {
    fakeServer([...SHARED(), row("ALP", "q-000050", { status: "answered" })]);
    await openInbox();
    expect(all("inbox-project-chip").map(text)).toEqual(["All 3", "TCK 2", "ALP 1"]);
    expect(chip("all")?.getAttribute("aria-pressed")).toBe("true");
    click(chip("ALP"));
    expect(all("inbox-row").map((el) => el.dataset.project)).toEqual(["ALP"]);
    expect(current()).toEqual(["ALP.q-000045"]);
    expect(location.search).toBe("?project=ALP");
    expect(text(one("inbox-tab-decide"))).toBe("To decide 1");
    click(one("inbox-tab-waiting"));
    expect(all("inbox-project-chip").map(text)).toEqual(["All 1", "TCK 0", "ALP 1"]);
    expect(location.search).toBe("?project=ALP&tab=waiting");
    click(chip("all"));
    expect(location.search).toBe("?tab=waiting");
  });

  it("?project= filters from the start; an unknown one shows everything and leaves the URL", async () => {
    fakeServer(SHARED());
    await openInbox("/q?project=TCK", 2);
    expect(chip("TCK")?.getAttribute("aria-pressed")).toBe("true");
    for (const destroy of cleanup.splice(0)) destroy();
    resetQueries();
    await openInbox("/q?project=NOPE");
    expect(chip("all")?.getAttribute("aria-pressed")).toBe("true");
    expect(location.search).toBe("");
  });

  it("an empty filter says so and offers the rest; an undo of another project clears it", async () => {
    const server = fakeServer(SHARED());
    await openInbox("/q?project=ALP", 1);
    decide(1);
    await settled(() => expect(text(one("nothing-to-decide"))).toContain("Nothing to decide in ALP"));
    expect(text(one("nothing-show-all"))).toBe("Show all projects (2 to decide)");
    click(one("nothing-show-all"));
    expect(all("inbox-row").length).toBeGreaterThanOrEqual(2);
    click(chip("TCK"));
    press("u");
    await settled(() => expect(current()).toEqual(["ALP.q-000045"]));
    expect(location.search).not.toContain("project=");
    expect(writes(server.calls).at(-1)).toBe("DELETE /api/projects/ALP/tasks/ALP-0001/questions/q-000045/approve");
  });

  it("one project with questions: no chips", async () => {
    fakeServer([row("TCK", "q-000045")]);
    await openInbox("/q", 1);
    expect(one("inbox-projects")).toBeNull();
  });
});

describe("undo carries its project", () => {
  it("decided on /q, undone from another project's inbox: it writes to its own project and moves nothing there", async () => {
    const answered = row("ALP", "q-000047", { status: "answered", suggestions: [{ text: "x", approved: true }] });
    const server = fakeServer([...SHARED(), answered]);
    await openInbox();
    decide(1);
    await settled(() => expect(undo.current?.project).toBe("TCK"));
    go("/ALP/q?tab=waiting");
    await settled(() => expect(current()).toEqual(["ALP.q-000047"]));
    expect(one("undo-toast")?.dataset.project).toBe("TCK");
    press("u");
    await settled(() => expect(undo.current).toBeNull());
    expect(writes(server.calls)).toEqual([
      "POST /api/projects/TCK/tasks/TCK-0001/questions/q-000045/approve",
      "DELETE /api/projects/TCK/tasks/TCK-0001/questions/q-000045/approve",
    ]);
    expect(location.pathname).toBe("/ALP/q");
    expect(current()).toEqual(["ALP.q-000047"]); // not To decide's q-000045
    expect(server.rows.map((r) => r.status)).toEqual(["open", "open", "open", "answered"]);
  });

  it("decided in a project, undone on /q: the row is selected there", async () => {
    const server = fakeServer(SHARED());
    await openInbox("/ALP/q", 1);
    decide(1);
    await settled(() => expect(undo.current?.project).toBe("ALP"));
    go("/q");
    await settled(() => expect(current()).toEqual(["TCK.q-000045"]));
    click(one("undo-run"));
    await settled(() => expect(current()).toEqual(["ALP.q-000045"]));
    expect(writes(server.calls).at(-1)).toBe("DELETE /api/projects/ALP/tasks/ALP-0001/questions/q-000045/approve");
  });

  it("the question page ignores an undo of another project's question", async () => {
    const server = fakeServer(SHARED());
    await openInbox();
    decide(1);
    await settled(() => expect(undo.current?.project).toBe("TCK"));
    go("/ALP/q/q-000045");
    await settled(() => expect(text(one("q-question"))).toBe("ALP asks q-000045?"));
    press("u");
    await settled(() => expect(undo.current).toBeNull());
    expect(writes(server.calls).at(-1)).toContain("DELETE /api/projects/TCK/");
    expect(location.pathname).toBe("/ALP/q/q-000045");
  });
});

describe("the global feed", () => {
  const HELLO = { type: "hello", fallback: { poll_ms: 50 } };
  const openStreams = (server: ReturnType<typeof fakeServer>) =>
    server.streams.filter((s) => s.open).map((s) => s.path);

  it("is the only feed on /q, one per tab, and closes on leaving", async () => {
    const server = fakeServer(SHARED());
    await openInbox();
    expect(openStreams(server)).toEqual(["/api/events"]);
    go("/q"); // the same page again
    expect(server.streams).toHaveLength(1);
    go("/ALP/q");
    expect(openStreams(server)).toEqual(["/api/projects/ALP/events"]);
    go("/q");
    expect(openStreams(server)).toEqual(["/api/events"]);
    go("/");
    expect(openStreams(server)).toEqual([]);
  });

  it("a hello refetches; a project event refetches without moving the selection or a draft", async () => {
    const server = fakeServer(SHARED());
    await openInbox("/q?q=ALP.q-000045");
    const before = globalReads(server.calls).length;
    server.streams[0]!.send(HELLO);
    await settled(() => expect(globalReads(server.calls)).toHaveLength(before + 1));
    press("a");
    const box = one("q-box-text") as HTMLTextAreaElement;
    box.value = "half-typed";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    box.focus();
    server.rows = [row("TCK", "q-000099", { blocking: true }), ...server.rows];
    server.streams[0]!.send({ type: "project", project: "TCK", kind: "changed" });
    await settled(() => expect(all("inbox-row")).toHaveLength(4));
    expect(current()).toEqual(["ALP.q-000045"]);
    expect(one("q-box-text")).toBe(box);
    expect(document.activeElement).toBe(box);
    expect(box.value).toBe("half-typed");
  });

  it("a burst of events is one refetch in flight and one behind it", async () => {
    const server = fakeServer(SHARED());
    await openInbox();
    server.streams[0]!.send(HELLO);
    await settled(() => expect(globalReads(server.calls)).toHaveLength(2));
    await new Promise((resolve) => setTimeout(resolve, 0));
    for (let n = 0; n < 5; n++) server.streams[0]!.send({ type: "project", project: "ALP", kind: "changed" });
    await settled(() => expect(globalReads(server.calls)).toHaveLength(4));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(globalReads(server.calls)).toHaveLength(4);
  });

  it("a project event drops that project's cached queries; a gap drops what is off screen", async () => {
    const server = fakeServer(SHARED());
    const keys = ["TCK|/api/tasks", "ALP|/api/tasks"];
    const cached = () => keys.map((key) => useQuery(key, () => Promise.resolve("again")).data);
    for (const key of keys) useQuery(key, () => Promise.resolve("first"));
    await openInbox();
    server.streams[0]!.send(HELLO);
    await settled(() => expect(globalReads(server.calls)).toHaveLength(2));
    server.streams[0]!.send({ type: "project", project: "TCK", kind: "changed" });
    await settled(() => expect(globalReads(server.calls)).toHaveLength(3));
    expect(cached()).toEqual([undefined, "first"]);
    server.streams[0]!.send({ type: "gap", missed: 3 });
    await settled(() => expect(globalReads(server.calls)).toHaveLength(4));
    expect(cached()[1]).toBeUndefined();
  });

  it("a lost stream shows the banner, polls, reconnects, and refetches on the next hello", async () => {
    const server = fakeServer(SHARED());
    await openInbox();
    server.streams[0]!.send(HELLO);
    await settled(() => expect(globalReads(server.calls)).toHaveLength(2));
    vi.useFakeTimers();
    server.streams[0]!.end();
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(one("feed-paused")).not.toBeNull();
    await vi.advanceTimersByTimeAsync(120); // two polls at the hello's cadence
    expect(globalReads(server.calls)).toHaveLength(4);
    await vi.advanceTimersByTimeAsync(3000);
    expect(server.streams).toHaveLength(2);
    const before = globalReads(server.calls).length;
    server.streams[1]!.send(HELLO);
    await vi.advanceTimersByTimeAsync(0);
    flushSync();
    expect(one("feed-paused")).toBeNull();
    expect(globalReads(server.calls)).toHaveLength(before + 1);
    await vi.advanceTimersByTimeAsync(500); // polling stopped
    expect(globalReads(server.calls)).toHaveLength(before + 1);
    // Leaving while a retry is pending never reopens it.
    server.streams[1]!.end();
    await vi.advanceTimersByTimeAsync(0);
    go("/");
    await vi.advanceTimersByTimeAsync(10_000);
    expect(server.streams).toHaveLength(2);
  });

  it("a hidden tab releases the stream and refetches once it is back", async () => {
    const server = fakeServer(SHARED());
    await openInbox();
    const hide = (hidden: boolean) => {
      vi.spyOn(document, "hidden", "get").mockReturnValue(hidden);
      document.dispatchEvent(new Event("visibilitychange"));
    };
    hide(true);
    expect(openStreams(server)).toEqual([]);
    hide(false);
    expect(openStreams(server)).toEqual(["/api/events"]);
    const before = globalReads(server.calls).length;
    server.streams[1]!.send(HELLO);
    await settled(() => expect(globalReads(server.calls)).toHaveLength(before + 1));
  });
});

describe("queries", () => {
  it("an older answer never overwrites a newer one", async () => {
    const answers: Array<(value: string) => void> = [];
    const query = useQuery("/api/race", () => new Promise<string>((resolve) => answers.push(resolve)));
    trackMounted(query, true);
    const refetched = invalidate("/api/race");
    answers[1]!("new");
    await refetched;
    answers[0]!("old");
    await Promise.resolve();
    expect(query.data).toBe("new");
    expect(query.loading).toBe(false);
  });
});

describe("a project that cannot be read", () => {
  const GONE = { code: "not_found", message: "/gone/.ticket/config.toml is missing", details: null };

  it("is one line naming it; the others still work", async () => {
    const server = fakeServer(SHARED(), ["TCK", "ALP", "BRK"]);
    server.errors.BRK = GONE;
    await openInbox();
    const lines = all("inbox-project-error");
    expect(lines.map((el) => el.dataset.project)).toEqual(["BRK"]);
    expect(text(lines[0]!.querySelector("summary"))).toBe("BRK could not be read");
    expect(lines[0]!.textContent).toContain(GONE.message);
    expect(all("inbox-project-chip").map((el) => el.dataset.project)).toEqual(["all", "TCK", "ALP"]);
    decide(1);
    await settled(() => expect(inboxRow("TCK", "q-000045")?.dataset.done).toBe("true"));
  });

  it("failing while it is on screen keeps its rows, the selection and the filter", async () => {
    const server = fakeServer(SHARED());
    await openInbox("/q?project=ALP", 1);
    press("a");
    const box = one("q-box-text");
    server.errors.ALP = GONE;
    await invalidate("/api/questions");
    await settled(() => expect(all("inbox-project-error")).toHaveLength(1));
    expect(current()).toEqual(["ALP.q-000045"]);
    expect(one("q-box-text")).toBe(box);
    expect(location.search).toBe("?project=ALP");
    delete server.errors.ALP;
    await invalidate("/api/questions");
    await settled(() => expect(all("inbox-project-error")).toHaveLength(0));
    expect(current()).toEqual(["ALP.q-000045"]);
  });

  it("every project unreadable is not an empty inbox", async () => {
    const server = fakeServer(SHARED());
    server.errors = { TCK: GONE, ALP: GONE };
    open("/q?project=ALP");
    await settled(() => expect(one("inbox-none-readable")).not.toBeNull());
    expect(one("nothing-to-decide")).toBeNull();
    expect(all("inbox-project-error")).toHaveLength(2);
    expect(location.search).toBe("?project=ALP"); // asked for, and back once readable
  });

  it("the request itself failing shows its message", async () => {
    const server = fakeServer(SHARED());
    server.override = (_method, path) =>
      path === "/api/questions" ? envelopeError(500, "registry", "registry is not valid TOML") : null;
    open("/q");
    await settled(() => expect(text(one("inbox-error"))).toBe("registry is not valid TOML"));
  });
});

describe("empty states", () => {
  it("nothing to decide anywhere, and how many wait on agents", async () => {
    fakeServer([row("TCK", "q-000045", { status: "answered" }), row("ALP", "q-000046", { status: "answered" })]);
    open("/q");
    await settled(() => expect(text(one("nothing-to-decide"))).toContain("Nothing to decide anywhere"));
    expect(text(one("nothing-waiting"))).toBe("2 questions are waiting on the agent.");
  });

  it("with a project unreadable it claims only what it read", async () => {
    const server = fakeServer([], ["TCK", "BRK"]);
    server.errors.BRK = { code: "io", message: "x", details: null };
    open("/q");
    await settled(() => expect(text(one("nothing-to-decide"))).toContain("Nothing to decide in the projects that could be read"));
  });

  it("no registered projects: the init hint", async () => {
    fakeServer([], []);
    open("/q");
    await settled(() => expect(text(one("inbox-no-projects"))).toContain("ticket init"));
    expect(one("nothing-to-decide")).toBeNull();
  });
});

describe("the ways in", () => {
  it("the picker's line counts every project and opens /q", async () => {
    fakeServer(SHARED());
    open("/");
    await settled(() => expect(text(one("root-all-questions"))).toBe("3 to decide across all projects"));
    click(one("root-all-questions"));
    expect(location.pathname).toBe("/q");
  });

  it("the line is hidden at 0, on an error, and never asked for before a redirect", async () => {
    const server = fakeServer([row("TCK", "q-000045", { status: "answered" })]);
    open("/");
    await settled(() => expect(globalReads(server.calls)).toHaveLength(1));
    await settled(() => expect(all("project-card")).toHaveLength(2));
    expect(one("root-all-questions")).toBeNull();

    for (const destroy of cleanup.splice(0)) destroy();
    resetQueries();
    const failing = fakeServer(SHARED());
    failing.override = (_method, path) => (path === "/api/questions" ? envelopeError(500, "io", "no") : null);
    open("/");
    await settled(() => expect(all("project-card")).toHaveLength(2));
    await settled(() => expect(globalReads(failing.calls)).toHaveLength(1));
    expect(one("root-all-questions")).toBeNull();

    for (const destroy of cleanup.splice(0)) destroy();
    resetQueries();
    const served = fakeServer(SHARED());
    served.served = "TCK";
    open("/");
    await settled(() => expect(location.pathname).toBe("/TCK/board"));
    expect(globalReads(served.calls)).toEqual([]);
  });

  it("coming back to the picker counts afresh", async () => {
    const server = fakeServer(SHARED());
    open("/");
    await settled(() => expect(text(one("root-all-questions"))).toContain("3 to decide"));
    go("/ALP/q");
    server.rows = server.rows.slice(0, 1);
    go("/");
    await settled(() => expect(text(one("root-all-questions"))).toContain("1 to decide"));
  });

  it("the switcher and the palette lead there; the palette on /q has commands and ids", async () => {
    const server = fakeServer(SHARED());
    open("/TCK/q");
    await settled(() => expect(all("inbox-row").length).toBe(2));
    openMenu("project-switcher");
    await settled(() => expect(one("project-item-all")).not.toBeNull());
    click(one("project-item-all"));
    expect(location.pathname).toBe("/q");
    await settled(() => expect(all("inbox-row").length).toBe(3));

    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true }));
    flushSync();
    expect(palette.open).toBe(true);
    const labels = all("palette-command").map(text);
    expect(labels.some((label) => label?.startsWith("Switch project"))).toBe(true);
    expect(labels.some((label) => label?.startsWith("Go to") || label?.startsWith("New ticket"))).toBe(false);
    const reads = server.calls.length;
    const input = one("palette-input") as HTMLInputElement;
    input.value = "TCK-0001";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await new Promise((resolve) => setTimeout(resolve, 220)); // past the search debounce
    // An id is looked up in every project (TCK-9hkw); nothing is searched.
    expect(server.calls.slice(reads)).toEqual(["GET /api/lookup?q=TCK-0001"]);
    closePalette();

    go("/ALP");
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "k", metaKey: true, bubbles: true }));
    flushSync();
    const entry = all("palette-command").find((el) => text(el)?.startsWith("All questions"));
    click(entry);
    expect(location.pathname).toBe("/q");
  });
});

it("questionKey is what every store keys by", () => {
  expect(questionKey("TCK", "q-1")).not.toBe(questionKey("ALP", "q-1"));
  expect(draftKey("TCK", "q-1", "note")).not.toBe(draftKey("ALP", "q-1", "note"));
});
