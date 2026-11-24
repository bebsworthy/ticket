// The Q&A surfaces (TCK-0027): the pure helpers (grouping/order, the
// approve guard matrix, overwrite-confirm, badge count, excerpt/age,
// deep-link params) plus the Detail Questions tab flows over jsdom —
// approve/refetch, the guard error surfaced verbatim, multi-approve,
// answer overwrite confirm, the guarded force-resolve, answered collapse,
// resolved chips, and the focus-pulse deep link; then the inbox route
// (TCK-t8a2: the triage list beside one decision panel). The browser half
// (THE LOOP with a real CLI) lives in e2e/questions.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Detail from "../src/routes/Detail.svelte";
import Questions from "../src/routes/Questions.svelte";
import QuestionsBadge from "../src/components/QuestionsBadge.svelte";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";
import { undo } from "../src/lib/undo.svelte.ts";
import type { AssetRow, QuestionInboxRow, QuestionView, Ticket } from "../src/api/types.ts";
import { jsonResponse, mountInto, navigate, ok, apiUrl } from "./helpers.ts";
import {
  absoluteStamp,
  ageAgo,
  ageOf,
  compactAge,
  decisionDate,
  detailFocusLink,
  groupQuestions,
  inboxExcerpt,
  localDate,
  toDecideCount,
  outcomeOf,
  parseQuestionsParams,
  resolveFocusQid,
} from "../src/lib/questions.ts";

// --- pure helpers -----------------------------------------------------------------

function view(partial: Partial<QuestionView>): QuestionView {
  return {
    id: "q-000001",
    date: "2026-08-24T18:00:00Z",
    status: "open",
    question: "q?",
    suggestions: [],
    answer: null,
    ...partial,
  };
}

describe("groupQuestions", () => {
  it("splits by status and orders each group oldest-first", () => {
    const groups = groupQuestions([
      view({ id: "q-000003", status: "resolved" }),
      view({ id: "q-000002", status: "answered" }),
      view({ id: "q-000005", status: "open" }),
      view({ id: "q-000001", status: "open" }),
      view({ id: "q-000004", status: "answered" }),
    ]);
    expect(groups.open.map((row) => row.id)).toEqual(["q-000001", "q-000005"]);
    expect(groups.answered.map((row) => row.id)).toEqual(["q-000002", "q-000004"]);
    expect(groups.resolved.map((row) => row.id)).toEqual(["q-000003"]);
  });

  it("dedupes a qid across groups, keeping the freshest by transition (the stale-open duplicate)", () => {
    // The three-query merge frame: the open payload is stale (still
    // holds q-000001) while the answered payload already refetched it —
    // one card, the fresh ANSWERED row (the verifier's strict-mode
    // duplicate: stale OPEN + fresh ANSWERED rendered simultaneously).
    const staleOpen = view({ id: "q-000001", status: "open", question: "stale" });
    const freshAnswered = view({
      id: "q-000001",
      status: "answered",
      question: "fresh",
      answer: { date: "2026-08-24T18:00:00Z", text: "yes" },
    });
    const groups = groupQuestions([staleOpen, freshAnswered]);
    expect(groups.open).toHaveLength(0);
    expect(groups.answered).toHaveLength(1);
    expect(groups.answered[0]?.question).toBe("fresh");

    // Order-independent, and resolved outranks answered the same way.
    const flipped = groupQuestions([
      freshAnswered,
      view({ id: "q-000001", status: "resolved" }),
    ]);
    expect(flipped.answered).toHaveLength(0);
    expect(flipped.resolved.map((row) => row.id)).toEqual(["q-000001"]);
    // A duplicate never leaks into the other groups' counts.
    expect([...flipped.open, ...flipped.answered, ...flipped.resolved]).toHaveLength(1);
  });

  it("lets a reopen move a question backwards: the later revised stamp wins (TCK-0106)", () => {
    // Stale RESOLVED payload beside the fresh reopened (ANSWERED) row:
    // the transition rank alone would keep the stale resolved chip.
    const staleResolved = view({ id: "q-000001", status: "resolved", question: "stale" });
    const reopened = view({
      id: "q-000001",
      status: "answered",
      question: "fresh",
      revised: "2026-10-23T13:00:00Z",
    });
    for (const rows of [[staleResolved, reopened], [reopened, staleResolved]]) {
      const groups = groupQuestions(rows);
      expect(groups.resolved).toHaveLength(0);
      expect(groups.answered[0]?.question).toBe("fresh");
    }
    // Re-resolved after the reopen (same stamp): the transition rank decides.
    const reResolved = view({ id: "q-000001", status: "resolved", revised: "2026-10-23T13:00:00Z" });
    const again = groupQuestions([reopened, reResolved]);
    expect(again.answered).toHaveLength(0);
    expect(again.resolved).toHaveLength(1);
  });
});

describe("badge + inbox row math", () => {
  it("toDecideCount counts the open rows not flagged for clarification (TCK-t8a2)", () => {
    const rows = [
      { ...view({ id: "q-1", status: "open" }), ticket: "TCK-0001", ticket_title: "a", ticket_deleted: false },
      { ...view({ id: "q-2", status: "answered" }), ticket: "TCK-0001", ticket_title: "a", ticket_deleted: false },
      { ...view({ id: "q-3", status: "open" }), ticket: "TCK-0002", ticket_title: "b", ticket_deleted: false },
      {
        ...view({ id: "q-4", status: "open", clarify: { note: null, date: "2026-08-24T19:00:00Z" } }),
        ticket: "TCK-0002",
        ticket_title: "b",
        ticket_deleted: false,
      },
    ];
    expect(toDecideCount(rows)).toBe(2);
    expect(toDecideCount([])).toBe(0);
  });

  it("excerpt flattens the first line and cuts with an ellipsis", () => {
    expect(inboxExcerpt("one line\nsecond line")).toBe("one line");
    expect(inboxExcerpt("  spaced   out  ")).toBe("spaced out");
    expect(inboxExcerpt("x".repeat(100), 10)).toBe("xxxxxxxxxx…");
  });

  it("ageOf walks just-now → m → h → d → date", () => {
    const now = Date.parse("2026-08-24T18:00:00Z");
    expect(ageOf("2026-08-24T17:59:30Z", now)).toBe("just now");
    expect(ageOf("2026-08-24T17:45:00Z", now)).toBe("15m");
    expect(ageOf("2026-08-24T15:00:00Z", now)).toBe("3h");
    expect(ageOf("2026-08-22T18:00:00Z", now)).toBe("2d");
    expect(ageOf("2026-08-01T18:00:00Z", now)).toBe("2026-08-01");
    // TCK-0107: the fallback date is the LOCAL day (02:00Z is the 1st's evening in New York).
    expect(ageOf("2026-08-02T02:00:00Z", now)).toBe("2026-08-01");
    expect(ageOf("not-a-date", now)).toBe("not-a-date");
  });

  it("ageAgo suffixes only the relative form (TCK-0096)", () => {
    const now = Date.parse("2026-08-24T18:00:00Z");
    expect(ageAgo("2026-08-24T17:45:00Z", now)).toBe("15m ago");
    expect(ageAgo("2026-08-24T15:00:00Z", now)).toBe("3h ago");
    expect(ageAgo("2026-08-21T18:00:00Z", now)).toBe("3d ago");
    expect(ageAgo("2026-08-17T18:00:00Z", now)).toBe("7d ago"); // the last relative day
    // Past a week the date stands alone — never "2026-08-01 ago".
    expect(ageAgo("2026-08-01T18:00:00Z", now)).toBe("2026-08-01");
    expect(ageAgo("2026-08-24T17:59:30Z", now)).toBe("just now");
    expect(ageAgo("not-a-date", now)).toBe("not-a-date");
  });

  it("compactAge is always an age — weeks, months, years past the week (TCK-0098)", () => {
    const now = Date.parse("2026-08-24T18:00:00Z");
    expect(compactAge("2026-08-24T17:59:30Z", now)).toBe("now");
    expect(compactAge("2026-08-24T17:45:00Z", now)).toBe("15m");
    expect(compactAge("2026-08-21T18:00:00Z", now)).toBe("3d");
    expect(compactAge("2026-08-17T18:00:00Z", now)).toBe("7d"); // the inbox's last relative day
    expect(compactAge("2026-08-16T18:00:00Z", now)).toBe("1w");
    expect(compactAge("2026-08-03T18:00:00Z", now)).toBe("3w");
    expect(compactAge("2026-06-24T18:00:00Z", now)).toBe("2mo");
    expect(compactAge("2024-08-01T18:00:00Z", now)).toBe("2y");
    expect(compactAge("not-a-date", now)).toBe("not-a-date");
  });

  it("absoluteStamp renders a UTC wire stamp in the viewer's local zone (TCK-0107)", () => {
    // vitest pins TZ=America/New_York (vite.config.ts).
    expect(absoluteStamp("2026-08-24T18:05:09Z")).toBe("2026-08-24 14:05 EDT");
    expect(absoluteStamp("2026-01-10T18:05:09Z")).toBe("2026-01-10 13:05 EST");
    // Crossing local midnight moves the DATE too, not just the clock.
    expect(absoluteStamp("2026-08-25T02:30:00Z")).toBe("2026-08-24 22:30 EDT");
    expect(absoluteStamp("garbage")).toBe("garbage");
  });
});

describe("decisionDate + outcomeOf (TCK-y72z)", () => {
  const options = [
    { text: "one", approved: false },
    { text: "two", approved: true },
    { text: "three", approved: true },
  ];

  it("decisionDate prefers the server's decided, falls back to the answer date, else null", () => {
    expect(decisionDate(view({ status: "open", decided: null }))).toBeNull();
    expect(
      decisionDate(
        view({ status: "answered", decided: "2026-11-13T10:00:00Z", answer: { date: "2026-11-12T10:00:00Z", text: "x" } }),
      ),
    ).toBe("2026-11-13T10:00:00Z");
    // An older server without `decided`: the free answer's date.
    expect(decisionDate(view({ status: "answered", answer: { date: "2026-11-12T10:00:00Z", text: "x" } }))).toBe(
      "2026-11-12T10:00:00Z",
    );
    // …and an approval-only row on an older server has no date.
    expect(decisionDate(view({ status: "answered", suggestions: options }))).toBeNull();
  });

  it("outcomeOf reads options, free, both and none", () => {
    expect(outcomeOf(view({ status: "answered", suggestions: options }))).toEqual({
      approved: [
        { n: 2, text: "two" },
        { n: 3, text: "three" },
      ],
      answer: null,
      kind: "options",
    });
    expect(outcomeOf(view({ status: "answered", answer: { date: "d", text: "own words" } }))).toEqual({
      approved: [],
      answer: "own words",
      kind: "free",
    });
    expect(
      outcomeOf(view({ status: "answered", suggestions: options, answer: { date: "d", text: "a note" } })).kind,
    ).toBe("both");
    expect(outcomeOf(view({ status: "answered", suggestions: [{ text: "x", approved: false }] }))).toEqual({
      approved: [],
      answer: null,
      kind: "none",
    });
  });
});

describe("deep-link params", () => {
  it("parses tab + focus and ignores unknown tabs", () => {
    expect(parseQuestionsParams("?tab=questions&focus=q-000045")).toEqual({
      tab: "questions",
      focus: "q-000045",
    });
    expect(parseQuestionsParams("?tab=spec&edit=1")).toEqual({ tab: "spec", focus: null });
    expect(parseQuestionsParams("?tab=report")).toEqual({ tab: "report", focus: null });
    expect(parseQuestionsParams("?tab=desc")).toEqual({ tab: null, focus: null });
    expect(parseQuestionsParams("")).toEqual({ tab: null, focus: null });
  });

  it("resolveFocusQid follows a legacy id to the migrated question (TCK-0131)", () => {
    const rows = [
      { id: "q-7k2m9xq", was: "q-000045" },
      { id: "q-h3m8kfz" },
    ];
    expect(resolveFocusQid("q-000045", rows)).toBe("q-7k2m9xq");
    expect(resolveFocusQid("q-h3m8kfz", rows)).toBe("q-h3m8kfz");
    // Unknown ids (not loaded yet, or a typo) pass through unchanged.
    expect(resolveFocusQid("q-000046", rows)).toBe("q-000046");
    expect(resolveFocusQid(null, rows)).toBeNull();
  });

  it("detailFocusLink targets the tab with the pulse anchor", () => {
    expect(detailFocusLink("TCK", "TCK-0042", "q-000045")).toBe(
      "/TCK/t/TCK-0042?tab=questions&focus=q-000045",
    );
  });
});

// --- the Detail Questions tab over jsdom -------------------------------------------

const ID = "QA-0001";

function baseTicket(): Ticket {
  return {
    id: ID,
    num: 1,
    title: "Q&A host",
    status: "todo",
    theme: null,
    release: null,
    card_rank: null,
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:00:00Z",
    desc_hash: "aaaa1111aaaa1111",
    spec_hash: "bbbb2222bbbb2222",
    revision: "77bd0231e0f5aa42",
    description: "",
    spec: "",
    deleted_at: null,
  };
}

// The server-side question world (mutated by the test's POST handling).
const SUGGESTIONS = [
  { text: "Every write", approved: false },
  { text: "Debounced 500ms", approved: false },
];
let world: Record<"open" | "answered" | "resolved", QuestionView[]>;
const posts: Array<{ path: string; body: string }> = [];
let approveShouldFailWith: string | null = null;
// TCK-hg07: the ticket's assets (the show payload carries them).
let detailAssets: AssetRow[] = [];
// TCK-srfk: the banner hides on a soft-deleted ticket.
let detailDeleted = false;

function assetRow(id: string, filename: string, ticket = ID): AssetRow {
  return {
    id,
    ticket,
    filename,
    mime: "image/png",
    kind: "image",
    size: 10,
    sha256: "0".repeat(64),
    caption: null,
    reference: `![${filename}](assets/${filename})`,
    version: 1,
    former_names: [],
    created_at: "2026-08-24T12:00:00Z",
    updated_at: "2026-08-24T12:00:00Z",
    deleted_at: null,
  };
}

function resetWorld(): void {
  world = {
    open: [
      {
        id: "q-000001",
        date: "2026-08-24T12:00:00Z",
        status: "open",
        question: "Should the mirror regenerate on every write?",
        suggestions: SUGGESTIONS.map((s) => ({ ...s })),
        answer: null,
      },
    ],
    answered: [
      {
        id: "q-000002",
        date: "2026-08-23T09:00:00Z",
        status: "answered",
        question: "Settled earlier?",
        suggestions: [{ text: "yes", approved: true }],
        answer: { date: "2026-08-24T14:10:00Z", text: "went with yes" },
      },
    ],
    resolved: [
      { id: "q-000003", date: "2026-08-22T09:00:00Z", status: "resolved", question: "done?", suggestions: [], answer: null },
    ],
  };
}

function apiFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = apiUrl(input);
  const path = url.pathname;
  const method = init?.method ?? "GET";
  if (path === `/api/tasks/${ID}` && method === "GET") {
    return Promise.resolve(
      ok({
        ticket: baseTicket(),
        links: { blocks: [], blocked_by: [], related: [] },
        open_comments: 0,
        open_questions: world.open.length,
        open_question_ids: world.open.map((row) => row.id),
        open_comment_ids: [],
        comments: [],
        assets: detailAssets,
        deleted: detailDeleted,
      }),
    );
  }
  if (path === `/api/tasks/${ID}/desc`) {
    return Promise.resolve(ok({ target: "desc", hash: "d1", content: "# d\n" }));
  }
  if (path === `/api/tasks/${ID}/spec`) {
    return Promise.resolve(ok({ target: "spec", hash: "s1", content: "# s\n" }));
  }
  if (path === "/api/themes") return Promise.resolve(ok([]));
  if (path === `/api/tasks/${ID}/similar`) {
    // TCK-0060: the sidebar panel's fetch (not under test here).
    return Promise.resolve(ok({ engine: "fts", rows: [], shown: 0, total: 0 }));
  }
  if (path === `/api/tasks/${ID}/questions` && method === "GET") {
    const status = (url.searchParams.get("status") ?? "open") as keyof typeof world;
    const rows = world[status] ?? [];
    return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length }));
  }
  if (method === "POST") {
    posts.push({ path, body: String(init?.body) });
    const approve = path.match(/\/questions\/(q-\d+)\/approve$/);
    if (approve) {
      const qid = approve[1] as string;
      if (approveShouldFailWith) {
        return Promise.resolve(
          jsonResponse(
            { ok: false, error: { code: "invalid", message: approveShouldFailWith, details: null } },
            422,
          ),
        );
      }
      const suggestion = (JSON.parse(String(init?.body)) as { suggestion: number }).suggestion;
      const target =
        world.open.find((row) => row.id === qid) ?? world.answered.find((row) => row.id === qid);
      if (!target) throw new Error(`unknown qid ${qid}`);
      target.suggestions[suggestion - 1]!.approved = true;
      target.status = "answered";
      world.open = world.open.filter((row) => row.id !== qid);
      if (!world.answered.some((row) => row.id === target.id)) world.answered.push(target);
      world.answered.sort((a, b) => (a.id < b.id ? -1 : 1));
      return Promise.resolve(ok(target));
    }
    const answer = path.match(/\/questions\/(q-\d+)\/answer$/);
    if (answer) {
      const target = world.open.find((row) => row.id === answer[1]);
      if (!target) throw new Error("unknown qid");
      const text = (JSON.parse(String(init?.body)) as { text: string }).text;
      target.answer = { date: "2026-08-24T16:00:00Z", text };
      target.status = "answered";
      world.open = world.open.filter((row) => row !== target);
      world.answered.push(target);
      world.answered.sort((a, b) => (a.id < b.id ? -1 : 1));
      return Promise.resolve(ok(target));
    }
    const reopen = path.match(/\/questions\/(q-\d+)\/reopen$/);
    if (reopen) {
      const target = world.resolved.find((row) => row.id === reopen[1]);
      if (!target) throw new Error("unknown qid");
      target.suggestions = target.suggestions.map((s) => ({ ...s, approved: false }));
      target.status = target.answer ? "answered" : "open";
      target.revised = "2026-08-24T17:00:00Z";
      world.resolved = world.resolved.filter((row) => row !== target);
      world[target.status].push(target);
      return Promise.resolve(ok(target));
    }
    const resolve = path.match(/\/questions\/(q-\d+)\/resolve$/);
    if (resolve) {
      const target = world.answered.find((row) => row.id === resolve[1]);
      if (!target) throw new Error("unknown qid");
      target.status = "resolved";
      world.answered = world.answered.filter((row) => row !== target);
      world.resolved.push(target);
      return Promise.resolve(ok(target));
    }
  }
  return Promise.resolve(ok({ unexpected: path, method }));
}

async function waitFor(predicate: () => void): Promise<void> {
  await vi.waitFor(
    () => {
      flushSync();
      predicate();
    },
    { timeout: 2000 },
  );
}

let teardown = (): void => {};
// window.confirm stand-in: count the asks, answer from `next`.
const confirmState = { count: 0, next: true };
const confirmImpl = (): boolean => {
  confirmState.count += 1;
  return confirmState.next;
};

function mountDetail(search = ""): HTMLElement {
  history.pushState(null, "", `/QA/t/${ID}${search}`);
  const harness = mountInto(Detail, { code: "QA", id: ID, feed: new ProjectFeed() });
  teardown = harness.destroy;
  return harness.target;
}

beforeEach(() => {
  resetQueries();
  navigate("/QA/t/QA-0001");
  localStorage.clear();
  resetWorld();
  posts.length = 0;
  approveShouldFailWith = null;
  detailAssets = [];
  detailDeleted = false;
  confirmState.count = 0;
  confirmState.next = true;
  vi.stubGlobal("fetch", vi.fn(apiFetch));
  vi.stubGlobal("confirm", confirmImpl);
});

afterEach(() => {
  teardown();
  teardown = (): void => {};
  vi.unstubAllGlobals();
  localStorage.clear();
});

describe("the Detail Questions tab", () => {
  it("groups by status: open expanded, answered collapsed, resolved chips", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="question-card"]')) throw new Error("not loaded");
    });
    const open = target.querySelector('[data-testid="question-card"][data-qid="q-000001"]');
    expect(open?.getAttribute("data-status")).toBe("open");
    expect(open?.querySelector(".qstatus")?.textContent).toBe("open"); // TCK-paa6: one lowercase vocabulary
    expect(open?.querySelector('[data-testid="q-question"]')).toBeTruthy(); // expanded
    // TCK-paa6: option cards, nothing chosen, Decide inactive.
    expect(open?.querySelectorAll('[data-testid="q-option"]')).toHaveLength(2);
    expect(open?.querySelector('[aria-checked="true"]')).toBeNull();
    expect((open?.querySelector('[data-testid="q-decide"]') as HTMLButtonElement).disabled).toBe(true);

    const answered = target.querySelector(
      '[data-testid="question-card"][data-qid="q-000002"]',
    ) as HTMLElement;
    expect(answered?.getAttribute("data-status")).toBe("answered");
    expect(answered?.querySelector('[data-testid="q-question"]')).toBeNull(); // collapsed
    (answered?.querySelector('[data-testid="question-expand"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (!answered.querySelector('[data-testid="q-question"]')) throw new Error("not expanded");
    });
    // The answered block: the decided strip, answer blockquote, guarded resolve.
    expect(answered.querySelector('[data-testid="q-decided-choice"]')?.textContent).toBe("yes");
    expect(answered.querySelector('[data-testid="question-answer"]')?.textContent).toContain(
      "went with yes",
    );
    expect(answered.querySelector('[data-testid="question-resolve"]')).toBeTruthy();
    expect(answered.textContent).toContain("agent action — force close");

    const chips = target.querySelectorAll('[data-testid="resolved-chip"]');
    expect([...chips].map((chip) => chip.textContent)).toEqual(["q-000003"]);
  });

  it("TCK-y72z: a collapsed answered card shows its outcome, dated from decided for an approval", async () => {
    const hoursAgo = (hours: number): string => new Date(Date.now() - hours * 3_600_000).toISOString();
    world.answered[0]!.answer = null;
    world.answered[0]!.decided = hoursAgo(4);
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="question-card"][data-qid="q-000002"]')) throw new Error("not loaded");
    });
    const answered = target.querySelector('[data-testid="question-card"][data-qid="q-000002"]') as HTMLElement;
    expect(answered.querySelector('[data-testid="q-question"]')).toBeNull(); // still collapsed
    const outcome = answered.querySelector('[data-testid="q-outcome"]') as HTMLElement;
    expect(outcome.getAttribute("data-kind")).toBe("options");
    expect(outcome.querySelector('[data-testid="q-outcome-option"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "✓ Option 1 · yes",
    );
    expect(outcome.querySelector('[data-testid="q-outcome-date"]')?.textContent).toBe("4h ago");
    // The toggle now carries a date for an approval-only decision.
    const toggle = answered.querySelector('[data-testid="question-expand"]') as HTMLButtonElement;
    expect(toggle.textContent).toContain("(4h)");
    // Expanding swaps the outcome for the full decision layout.
    toggle.click();
    await waitFor(() => {
      if (!answered.querySelector('[data-testid="q-question"]')) throw new Error("not expanded");
    });
    expect(answered.querySelector('[data-testid="q-outcome"]')).toBeNull();
    // An open card never shows an outcome.
    const open = target.querySelector('[data-testid="question-card"][data-qid="q-000001"]') as HTMLElement;
    expect(open.querySelector('[data-testid="q-outcome"]')).toBeNull();
  });

  it("question headers show relative ages; the absolutes ride the tooltip (TCK-0054)", async () => {
    // Clock-relative fixtures: ageOf's fallback (the bare date) kicks in
    // past a week, so pinned ISO dates would rot as the calendar moves.
    const hoursAgo = (hours: number): string => new Date(Date.now() - hours * 3_600_000).toISOString();
    world.open[0]!.date = hoursAgo(3);
    world.answered[0]!.date = hoursAgo(30);
    world.answered[0]!.answer!.date = hoursAgo(20);
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="question-card"]')) throw new Error("not loaded");
    });
    // The open card's header (always expanded) is relative…
    const open = target.querySelector(
      '[data-testid="question-card"][data-qid="q-000001"]',
    ) as HTMLElement;
    const qdate = open.querySelector(".qdate") as HTMLElement;
    expect(qdate.textContent).toBe("3h");
    expect(qdate.getAttribute("title")).toBe(absoluteStamp(world.open[0]!.date)); // the absolute (local, TCK-0107) lives in the tooltip
    // …the collapsed answered card carries the ANSWER's age on its toggle…
    const answered = target.querySelector(
      '[data-testid="question-card"][data-qid="q-000002"]',
    ) as HTMLElement;
    const toggle = answered.querySelector('[data-testid="question-expand"]') as HTMLButtonElement;
    expect(toggle.textContent).toContain("(20h)");
    expect(toggle.getAttribute("title")).toBe(absoluteStamp(world.answered[0]!.answer!.date));
    // …and the answer blockquote stays relative once expanded.
    toggle.click();
    await waitFor(() => {
      if (!answered.querySelector('[data-testid="question-answer"]')) throw new Error("not expanded");
    });
    const stamp = answered.querySelector('[data-testid="question-answer"] span') as HTMLElement;
    expect(stamp.textContent).toBe("20h");
    expect(stamp.getAttribute("title")).toBe(absoluteStamp(world.answered[0]!.answer!.date));
    // No absolute timestamp renders anywhere in the tab.
    expect(target.querySelector('[data-testid="questions-tab"]')?.textContent).not.toMatch(/20\d\d-/);
  });

  it("TCK-paa6: a card click only chooses; Decide sends one approve and the card stays expanded", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-qid="q-000001"] [data-card="2"]')) throw new Error("not loaded");
    });
    const card = (): HTMLElement => target.querySelector('[data-testid="question-card"][data-qid="q-000001"]') as HTMLElement;
    (card().querySelector('[data-card="2"] [data-testid="q-option-title"]') as HTMLElement).click();
    flushSync();
    expect(posts.filter((post) => post.path.endsWith("/approve"))).toHaveLength(0);
    expect(card().querySelector('[data-card="2"]')?.getAttribute("aria-checked")).toBe("true");
    const decide = card().querySelector('[data-testid="q-decide"]') as HTMLButtonElement;
    expect(decide.textContent).toContain("Decide: Debounced 500ms");
    decide.click();
    await waitFor(() => {
      if (posts.filter((post) => post.path.endsWith("/approve")).length !== 1) throw new Error("no POST");
    });
    expect(posts.find((post) => post.path.endsWith("/approve"))?.body).toBe(JSON.stringify({ suggestion: 2 }));
    // The refetch lands it in the ANSWERED group; the card STAYS expanded
    // across the regroup so the decision is visible.
    await waitFor(() => {
      if (card()?.getAttribute("data-status") !== "answered") throw new Error("not answered");
    });
    expect(card().querySelector('[data-testid="q-decided-choice"]')?.textContent).toBe("Debounced 500ms");
  });

  it("surfaces the approve guard error VERBATIM (the house envelope message)", async () => {
    approveShouldFailWith =
      "suggestion 1 of question q-000001 is already approved (multi-select is legal — pick another, 1..=2)";
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-card="1"]')) throw new Error("not loaded");
    });
    (target.querySelector('[data-card="1"]') as HTMLElement).click();
    flushSync();
    (target.querySelector('[data-testid="q-decide"]') as HTMLButtonElement).click();
    await waitFor(() => {
      const error = target.querySelector('[data-testid="q-error"]');
      if (!error?.textContent?.includes("already approved")) throw new Error("no error");
    });
    expect(target.querySelector('[data-testid="q-error"]')?.textContent).toContain("multi-select is legal");
  });

  it("TCK-paa6: Change on a decided card re-opens the cards with the current choice", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="question-expand"][data-qid="q-000002"]')) throw new Error("not loaded");
    });
    (target.querySelector('[data-testid="question-expand"][data-qid="q-000002"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (!target.querySelector('[data-qid="q-000002"] [data-testid="q-change"]')) throw new Error("not expanded");
    });
    (target.querySelector('[data-qid="q-000002"] [data-testid="q-change"]') as HTMLButtonElement).click();
    flushSync();
    expect(target.querySelector('[data-qid="q-000002"] [data-card="1"]')?.getAttribute("aria-checked")).toBe("true");
    expect(target.querySelector('[data-qid="q-000002"] [data-testid="q-clarify-open"]')).toBeNull();
    // The same choice again writes nothing.
    (target.querySelector('[data-qid="q-000002"] [data-testid="q-decide"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (!target.querySelector('[data-qid="q-000002"] [data-testid="q-status-decided"]')) throw new Error("still changing");
    });
    expect(posts).toHaveLength(0);
  });

  it("question text and suggestions render inline markdown — code spans, bold — as DOM, never raw (TCK-0099)", async () => {
    world.open[0]!.question = "Should the `open` status count as **active** <b>work</b>?";
    world.open[0]!.suggestions = [
      { text: "Yes — `open` covers todo and doing", approved: false },
      { text: "No", approved: false },
    ];
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-qid="q-000001"] [data-testid="q-question"] code')) {
        throw new Error("not rendered");
      }
    });
    const text = target.querySelector('[data-qid="q-000001"] [data-testid="q-question"]') as HTMLElement;
    expect(text.querySelector("code")?.textContent).toBe("open");
    expect(text.querySelector("strong")?.textContent).toBe("active");
    expect(text.textContent).not.toContain("`");
    // Raw HTML stays TEXT (the renderer's by-construction rule) — no <b>.
    expect(text.querySelector("b")).toBeNull();
    expect(text.textContent).toContain("<b>work</b>");
    // Inline: the lone paragraph is unwrapped, no block <p> in the line.
    expect(text.querySelector("p")).toBeNull();
    const row = target.querySelector('[data-qid="q-000001"] [data-testid="q-option"][data-idx="0"]')!;
    expect(row.querySelector("code")?.textContent).toBe("open");
    expect(row.textContent).not.toContain("`");
  });

  it("TCK-czk2: the answer block and the collapsed outcome render the answer's assets", async () => {
    detailAssets = [assetRow("a-000001", "pic.png")];
    world.answered[0]!.answer!.text = "As here:\n\n![now](assets/pic.png)";
    const target = mountDetail("?tab=questions");
    const card = (): HTMLElement | null => target.querySelector('[data-testid="question-card"][data-qid="q-000002"]');
    const src = "/api/projects/QA/tasks/QA-0001/assets/a-000001?v=00000000";
    await waitFor(() => {
      const img = card()?.querySelector('[data-testid="q-outcome-note"] img.md-asset');
      expect(img?.getAttribute("src")).toBe(src);
    });
    (card()!.querySelector('[data-testid="question-expand"]') as HTMLButtonElement).click();
    await waitFor(() => {
      for (const id of ["question-answer", "q-decided-note"]) {
        expect(card()!.querySelector(`[data-testid="${id}"] img.md-asset`)?.getAttribute("src")).toBe(src);
      }
    });
    expect(card()!.querySelector('[data-testid="question-answer"]')?.textContent).not.toContain("![");
    expect(card()!.querySelector('[data-testid="question-answer"] [data-testid="question-answer-clear"]')).not.toBeNull();
  });

  it("asset images resolve in the question text and suggestions (TCK-hg07)", async () => {
    detailAssets = [assetRow("a-000001", "pic.png"), assetRow("a-000002", "alt.png")];
    world.open[0]!.question = "Which layout? ![now](assets/pic.png)";
    world.open[0]!.context = "The two candidates."; // a stored context: the question is not split
    world.open[0]!.suggestions = [
      { text: "This one ![alt](assets/alt.png)", approved: false },
      { text: "No", approved: false },
    ];
    const target = mountDetail("?tab=questions");
    const text = (): HTMLImageElement | null =>
      target.querySelector('[data-qid="q-000001"] [data-testid="q-question"] img');
    await waitFor(() => {
      if (!text()) throw new Error("not rendered");
    });
    expect(text()?.getAttribute("src")).toBe("/api/projects/QA/tasks/QA-0001/assets/a-000001?v=00000000");
    expect(text()?.className).toBe("md-img md-asset");
    const row = target.querySelector('[data-qid="q-000001"] [data-testid="q-option"][data-idx="0"]')!;
    expect(row.querySelector("img")?.getAttribute("src")).toBe("/api/projects/QA/tasks/QA-0001/assets/a-000002?v=00000000");
  });

  it("an own-words answer opens on demand; empty text never POSTs", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-qid="q-000001"] [data-testid="q-answer-open"]')) throw new Error("not loaded");
    });
    expect(target.querySelector('[data-qid="q-000001"] [data-testid="q-box-text"]')).toBeNull(); // closed by default
    (target.querySelector('[data-qid="q-000001"] [data-testid="q-answer-open"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (!target.querySelector('[data-qid="q-000001"] [data-testid="q-box-text"]')) throw new Error("no box");
    });
    const send = target.querySelector('[data-qid="q-000001"] [data-testid="q-box-send"]') as HTMLButtonElement;
    send.click();
    await waitFor(() => {
      const error = target.querySelector('[data-qid="q-000001"] [data-testid="q-error"]');
      if (!error?.textContent?.includes("Write the answer first")) throw new Error("no empty guard");
    });
    expect(posts.filter((post) => post.path.endsWith("/answer"))).toHaveLength(0);
    const area = target.querySelector('[data-qid="q-000001"] [data-testid="q-box-text"]') as HTMLTextAreaElement;
    area.value = "free answer";
    area.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    send.click();
    await waitFor(() => {
      if (posts.filter((post) => post.path.endsWith("/answer")).length !== 1) throw new Error("no POST");
    });
    expect(posts.find((post) => post.path.endsWith("/answer"))?.body).toBe(JSON.stringify({ text: "free answer" }));
    expect(confirmState.count).toBe(0);
  });

  it("resolve is confirm-guarded and collapses the card to a chip", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="question-expand"][data-qid="q-000002"]')) {
        throw new Error("not loaded");
      }
    });
    // The answered card is collapsed — expand to reach the guarded action.
    (target.querySelector('[data-testid="question-expand"][data-qid="q-000002"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (!target.querySelector('[data-testid="question-resolve"][data-qid="q-000002"]')) {
        throw new Error("not expanded");
      }
    });
    // Declining keeps the question answered.
    confirmState.next = false;
    (target.querySelector('[data-testid="question-resolve"][data-qid="q-000002"]') as HTMLButtonElement).click();
    expect(confirmState.count).toBe(1);
    expect(posts.filter((post) => post.path.endsWith("/resolve"))).toHaveLength(0);

    confirmState.next = true;
    (target.querySelector('[data-testid="question-resolve"][data-qid="q-000002"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (posts.filter((post) => post.path.endsWith("/resolve")).length !== 1) throw new Error("no POST");
    });
    await waitFor(() => {
      if (target.querySelector('[data-testid="question-card"][data-qid="q-000002"]')) {
        throw new Error("card still present");
      }
    });
    const chips = target.querySelectorAll('[data-testid="resolved-chip"]');
    expect([...chips].map((chip) => chip.textContent)).toContain("q-000002");
  });

  it("reopen is confirm-guarded and brings a resolved question back as a revised card (TCK-0106)", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="question-reopen"][data-qid="q-000003"]')) {
        throw new Error("not loaded");
      }
    });
    const reopen = () =>
      (target.querySelector('[data-testid="question-reopen"][data-qid="q-000003"]') as HTMLButtonElement).click();
    confirmState.next = false;
    reopen();
    expect(confirmState.count).toBe(1);
    expect(posts.filter((post) => post.path.endsWith("/reopen"))).toHaveLength(0);

    confirmState.next = true;
    reopen();
    await waitFor(() => {
      if (posts.filter((post) => post.path.endsWith("/reopen")).length !== 1) throw new Error("no POST");
    });
    // No answer text on q-000003 → it lands open, as an expanded card
    // carrying the revised marker; its chip is gone.
    await waitFor(() => {
      const card = target.querySelector('[data-testid="question-card"][data-qid="q-000003"]');
      if (card?.getAttribute("data-status") !== "open") throw new Error("not reopened");
    });
    expect(
      target.querySelector('[data-testid="question-card"][data-qid="q-000003"] [data-testid="question-revised"]'),
    ).not.toBeNull();
    expect(target.querySelector('[data-testid="resolved-chip"][data-qid="q-000003"]')).toBeNull();
  });

  it("the focus deep link opens the tab, expands + pulses the question", async () => {
    const target = mountDetail("?tab=questions&focus=q-000002");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="questions-tab"]')) throw new Error("tab not open");
    });
    // The editor did NOT mount (the deep link switched the tab).
    expect(target.querySelector('[data-testid="editor-source"]')).toBeNull();
    const card = target.querySelector('[data-testid="question-card"][data-qid="q-000002"]');
    expect(card?.getAttribute("data-focused")).toBe("true");
    expect(card?.className).toContain("focus-pulse");
    expect(card?.querySelector('[data-testid="q-question"]')).toBeTruthy(); // expanded by focus
  });
});

// --- the ticket page's decide banner and side column (TCK-srfk) --------------------

describe("the decide banner and side column (TCK-srfk)", () => {
  const $ = (selector: string): HTMLElement | null => document.querySelector<HTMLElement>(selector);
  const press = (key: string): KeyboardEvent => {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
    document.body.dispatchEvent(event);
    flushSync();
    return event;
  };
  const columnQid = (): string | null =>
    $('[data-testid="decide-column"] [data-testid="decision-panel"]')?.getAttribute("data-qid") ?? null;

  function secondOpen(): QuestionView {
    return {
      id: "q-000004",
      date: "2026-08-24T13:00:00Z",
      status: "open",
      question: "Which shard first?",
      suggestions: [
        { text: "east", approved: false },
        { text: "west", approved: false },
      ],
      answer: null,
    };
  }

  async function decideOn(qid: string, card = 1): Promise<void> {
    await waitFor(() => expect(columnQid()).toBe(qid));
    ($(`[data-testid="decide-column"] [data-card="${card}"] [data-testid="q-option-title"]`) as HTMLElement).click();
    flushSync();
    ($('[data-testid="decide-column"] [data-testid="q-decide"]') as HTMLButtonElement).click();
  }

  afterEach(() => {
    undo.dismiss();
  });

  it("the banner shows the To decide count and the first question (blocking first), with Decide", async () => {
    world.open.push({ ...secondOpen(), blocking: true });
    mountDetail();
    await waitFor(() => expect($('[data-testid="decide-banner"]')).not.toBeNull());
    expect($('[data-testid="decide-banner-count"]')?.textContent).toBe("2 open questions");
    expect($('[data-testid="decide-banner-title"]')?.textContent?.trim()).toBe("Which shard first?");
    const button = $('[data-testid="decide-open"]') as HTMLButtonElement;
    expect(button.textContent).toBe("Decide");
    expect(button.getAttribute("aria-pressed")).toBe("false");
    // It sits between the header and the tabs.
    expect($('[data-testid="decide-banner"]')?.nextElementSibling?.getAttribute("data-testid")).toBe("editor-tabs");
  });

  it("no banner with only clarify-flagged questions, on a deleted ticket, or embedded", async () => {
    world.open[0]!.clarify = { note: null, date: "2026-08-24T13:00:00Z" };
    mountDetail();
    await waitFor(() => expect($('[data-testid="open-questions-count"]')).not.toBeNull());
    expect($('[data-testid="decide-banner"]')).toBeNull();
    // With none to decide, the fact still switches to the tab.
    $('[data-testid="open-questions-count"]')!.click();
    flushSync();
    expect($('[data-testid="questions-tab"]')).not.toBeNull();
    teardown();
    resetQueries();

    world.open[0]!.clarify = null;
    detailDeleted = true;
    mountDetail();
    await waitFor(() => expect($('[data-testid="detail-deleted"]')).not.toBeNull());
    expect($('[data-testid="decide-banner"]')).toBeNull();
    teardown();
    resetQueries();

    detailDeleted = false;
    const harness = mountInto(Detail, { code: "QA", id: ID, feed: new ProjectFeed(), embedded: true });
    teardown = harness.destroy;
    await waitFor(() => expect($('[data-testid="open-questions-count"]')).not.toBeNull());
    expect($('[data-testid="decide-banner"]')).toBeNull();
  });

  it("Decide pushes ?decide= and opens the column without the ticket line; the page narrows", async () => {
    const target = mountDetail();
    await waitFor(() => expect($('[data-testid="decide-open"]')).not.toBeNull());
    const before = history.length;
    $('[data-testid="decide-open"]')!.click();
    flushSync();
    expect(new URLSearchParams(location.search).get("decide")).toBe("q-000001");
    expect(history.length).toBe(before + 1);
    expect(columnQid()).toBe("q-000001");
    expect($('[data-testid="decide-column"] [data-testid="q-ticket-line"]')).toBeNull();
    expect($('[data-testid="decide-column"] [data-testid="q-nav-pos"]')?.textContent).toBe("1 of 1");
    expect($('[data-testid="decide-column"] [data-testid="q-close"]')).not.toBeNull();
    expect(target.querySelector(".decide-wrap")?.classList.contains("deciding")).toBe(true);
    const button = $('[data-testid="decide-open"]') as HTMLButtonElement;
    expect(button.textContent).toBe("Deciding ▸");
    expect(button.getAttribute("aria-pressed")).toBe("true");
    // Nothing is dimmed: no backdrop anywhere.
    expect(target.querySelector(".backdrop, [data-testid='backdrop']")).toBeNull();
  });

  it("?decide= deep-links; popstate without it closes the column", async () => {
    mountDetail("?decide=q-000001");
    await waitFor(() => expect(columnQid()).toBe("q-000001"));
    history.replaceState(null, "", `/QA/t/${ID}`);
    window.dispatchEvent(new PopStateEvent("popstate"));
    flushSync();
    expect($('[data-testid="decide-column"]')).toBeNull();
  });

  it("the open-questions fact opens the column on the first question to decide", async () => {
    mountDetail();
    await waitFor(() => expect($('[data-testid="open-questions-count"]')).not.toBeNull());
    $('[data-testid="open-questions-count"]')!.click();
    flushSync();
    expect(columnQid()).toBe("q-000001");
  });

  it("Esc closes the column first, and only then leaves for the board", async () => {
    mountDetail("?decide=q-000001");
    await waitFor(() => expect(columnQid()).toBe("q-000001"));
    const first = press("Escape");
    expect(first.defaultPrevented).toBe(true);
    expect($('[data-testid="decide-column"]')).toBeNull();
    expect(location.pathname).toBe(`/QA/t/${ID}`);
    press("Escape");
    expect(location.pathname).toBe("/QA/board");
  });

  it("a decision advances to this ticket's next question after 600 ms, then closes after the last; undo stays", async () => {
    world.open.push(secondOpen());
    mountDetail("?decide=q-000001");
    await decideOn("q-000001");
    await waitFor(() => expect(posts.filter((post) => post.path.endsWith("/approve"))).toHaveLength(1));
    await waitFor(() => expect($('[data-testid="undo-toast"]')?.textContent).toContain("on QA-0001"));
    await waitFor(() => expect(columnQid()).toBe("q-000004"));
    expect(new URLSearchParams(location.search).get("decide")).toBe("q-000004");
    await decideOn("q-000004", 2);
    await waitFor(() => expect(posts.filter((post) => post.path.endsWith("/approve"))).toHaveLength(2));
    await waitFor(() => expect($('[data-testid="decide-column"]')).toBeNull());
    expect($('[data-testid="decide-banner"]')).toBeNull();
    expect($('[data-testid="undo-toast"]')).not.toBeNull();
  });

  it("embedded from a question: the header names it instead of the banner", async () => {
    const harness = mountInto(Detail, {
      code: "QA",
      id: ID,
      feed: new ProjectFeed(),
      embedded: true,
      fromQuestion: "q-000001",
    });
    teardown = harness.destroy;
    await waitFor(() => expect($('[data-testid="detail-from-question"]')).not.toBeNull());
    expect($('[data-testid="detail-from-question"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "1 open question · you are deciding q-000001",
    );
    expect($('[data-testid="decide-banner"]')).toBeNull();
    expect($('[data-testid="decide-open"]')).toBeNull();
    expect($('[data-testid="undo-toast"]')).toBeNull();
  });
});

// --- the inbox route over jsdom -----------------------------------------------------


// TCK-t8a2: the triage list beside one decision panel — grouping and row
// meta, j/k, the struck row and the 600 ms advance, undo, the tabs with a
// clarify row, the closed-ticket chip, Close question, the empty states,
// and the URL state.
describe("the inbox route", () => {
  type Row = QuestionInboxRow;
  let inboxRows: Row[];
  const sent: Array<{ method: string; path: string; body: string }> = [];

  function row(id: string, ticket: string, partial: Partial<Row> = {}): Row {
    return {
      ...view({ id, question: `Question ${id}?`, context: "Some context." }),
      suggestions: [
        { text: "first", approved: false },
        { text: "second", approved: false, recommended: true },
      ],
      ticket,
      ticket_title: { "TCK-0001": "Alpha", "TCK-0002": "Beta", "TCK-0003": "Gamma" }[ticket] ?? ticket,
      ticket_deleted: false,
      ticket_status: "todo",
      ...partial,
    };
  }

  function seed(): Row[] {
    return [
      row("q-a", "TCK-0001"),
      row("q-b", "TCK-0002", { blocking: true }),
      row("q-c", "TCK-0001", {
        question: "Plain?",
        context: null,
        suggestions: [
          { text: "yes", approved: false },
          { text: "no", approved: false },
        ],
      }),
      row("q-d", "TCK-0002", { clarify: { note: "Which beta?", date: "2026-08-24T19:00:00Z" } }),
      row("q-e", "TCK-0003", {
        status: "answered",
        ticket_status: "done",
        answer: { date: "2026-08-24T14:10:00Z", text: "Only the owner's phone." },
        decided: "2026-08-24T14:10:00Z",
      }),
      row("q-f", "TCK-0001", {
        status: "answered",
        suggestions: [
          { text: "first", approved: true },
          { text: "second", approved: false },
        ],
        decided: "2026-08-24T15:00:00Z",
      }),
    ];
  }

  function inboxFetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
    const url = apiUrl(input);
    const path = url.pathname;
    const method = init?.method ?? "GET";
    if (path === "/api/questions" && method === "GET") {
      const rows = inboxRows.map((one) => structuredClone(one));
      return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length }));
    }
    if (path === "/api/refs") return Promise.resolve(ok({ rows: [] }));
    // TCK-srfk: the drawer's embedded ticket.
    const task = /^\/api\/tasks\/(TCK-\d+)(\/[a-z]+)?$/.exec(path);
    if (task && method === "GET") {
      const id = task[1]!;
      const own = inboxRows.filter((one) => one.ticket === id);
      if (task[2] === "/questions") {
        const rows = own.filter((one) => one.status === (url.searchParams.get("status") ?? "open"));
        return Promise.resolve(ok({ rows, total: rows.length, shown: rows.length }));
      }
      if (task[2] === "/desc" || task[2] === "/spec") {
        return Promise.resolve(ok({ target: task[2].slice(1), hash: "h", content: `# ${id}\n` }));
      }
      if (task[2] === undefined) {
        const open = own.filter((one) => one.status === "open");
        return Promise.resolve(
          ok({
            ticket: { ...baseTicket(), id, title: own[0]?.ticket_title ?? id },
            links: { blocks: [], blocked_by: [], related: [] },
            open_comments: 0,
            open_questions: open.length,
            open_question_ids: open.map((one) => one.id),
            open_comment_ids: [],
            comments: [],
            assets: [],
            deleted: false,
          }),
        );
      }
      return Promise.resolve(jsonResponse({ ok: false, error: { code: "not_found", message: "no", details: null } }, 404));
    }
    if (path === "/api/themes") return Promise.resolve(ok([]));
    sent.push({ method, path, body: String(init?.body ?? "") });
    const hit = /\/questions\/(q-[a-z]+)\/(approve|resolve)(?:\/\d+)?$/.exec(path);
    const target = hit ? inboxRows.find((one) => one.id === hit[1]) : undefined;
    if (hit && target) {
      if (hit[2] === "resolve") {
        inboxRows = inboxRows.filter((one) => one !== target);
        return Promise.resolve(ok({ ...target, status: "resolved" }));
      }
      if (method === "POST") {
        const n = (JSON.parse(String(init?.body)) as { suggestion: number }).suggestion;
        target.suggestions = target.suggestions.map((s, index) => ({ ...s, approved: index === n - 1 }));
        target.status = "answered";
      } else {
        target.suggestions = target.suggestions.map((s) => ({ ...s, approved: false }));
        target.status = "open";
      }
      return Promise.resolve(ok(structuredClone(target)));
    }
    return Promise.resolve(ok({ unexpected: path, method }));
  }

  beforeEach(() => {
    inboxRows = seed();
    sent.length = 0;
    navigate("/TCK/q");
    vi.stubGlobal("fetch", vi.fn(inboxFetch));
    Element.prototype.scrollIntoView = () => {};
  });

  afterEach(() => {
    undo.dismiss();
    vi.useRealTimers();
  });

  const $ = (selector: string): HTMLElement | null => document.querySelector<HTMLElement>(selector);
  const rowIds = (): string[] =>
    [...document.querySelectorAll('[data-testid="inbox-row"]')].map((el) => el.getAttribute("data-qid") ?? "");
  const current = (): string | null =>
    $('[data-testid="inbox-row"][aria-current="true"]')?.getAttribute("data-qid") ?? null;
  const panelQid = (): string | null => $('[data-testid="inbox-panel"] [data-testid="decision-panel"]')?.getAttribute("data-qid") ?? null;
  const rowEl = (qid: string): HTMLElement => $(`[data-testid="inbox-row"][data-qid="${qid}"]`)!;
  const press = (key: string): KeyboardEvent => {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
    document.body.dispatchEvent(event);
    flushSync();
    return event;
  };
  const click = (el: HTMLElement | null): void => {
    el!.click();
    flushSync();
  };

  async function mountInbox(): Promise<HTMLElement> {
    const harness = mountInto(Questions, { code: "TCK", feed: new ProjectFeed() });
    teardown = harness.destroy;
    await waitFor(() => expect(rowIds().length).toBeGreaterThan(0));
    return harness.target;
  }

  /** Advance fake time and let the fetch microtasks land. */
  async function elapse(ms: number): Promise<void> {
    await vi.advanceTimersByTimeAsync(ms);
    flushSync();
  }

  it("groups by ticket in triage order: the blocking question's ticket leads; rows carry their meta", async () => {
    await mountInbox();
    const groups = [...document.querySelectorAll('[data-testid="inbox-group"]')];
    expect(groups.map((el) => el.getAttribute("data-ticket"))).toEqual(["TCK-0002", "TCK-0001"]);
    const link = groups[0]!.querySelector('[data-testid="inbox-group-link"]')!;
    expect(link.getAttribute("aria-label")).toBe("Open ticket TCK-0002: Beta");
    expect(link.getAttribute("href")).toBe("/TCK/t/TCK-0002");
    expect(rowIds()).toEqual(["q-b", "q-a", "q-c"]);
    // The meta: the age, ● blocking only when blocking, the recommendation.
    expect(rowEl("q-b").querySelector('[data-testid="inbox-blocking"]')?.textContent).toBe("● blocking");
    expect(rowEl("q-a").querySelector('[data-testid="inbox-blocking"]')).toBeNull();
    expect(rowEl("q-a").querySelector('[data-testid="inbox-rec"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe("→ second");
    expect(rowEl("q-c").querySelector('[data-testid="inbox-rec"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "no recommendation · no context",
    );
    expect(rowEl("q-a").querySelector('[data-testid="inbox-age"]')?.textContent).toBe(ageOf("2026-08-24T18:00:00Z"));
    // A button per row; the first is selected and its panel shows, N of M in list order.
    expect(rowEl("q-b").tagName).toBe("BUTTON");
    expect(current()).toBe("q-b");
    expect(panelQid()).toBe("q-b");
    expect($('[data-testid="q-nav-pos"]')?.textContent).toBe("1 of 3");
    // The tabs: To decide 3 (not the clarify-flagged q-d), Waiting on agent 3.
    expect($('[data-testid="inbox-tab-decide"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe("To decide 3");
    expect($('[data-testid="inbox-tab-waiting"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe("Waiting on agent 3");
    expect(location.search).toBe(""); // the default carries no params
  });

  it("j/k move the panel (clamped) and nothing expands; a click selects; o opens the ticket drawer", async () => {
    await mountInbox();
    press("j");
    expect(current()).toBe("q-a");
    expect(panelQid()).toBe("q-a");
    expect($('[data-testid="q-nav-pos"]')?.textContent).toBe("2 of 3");
    expect(location.search).toBe("?q=q-a");
    press("j");
    press("j"); // clamped
    expect(current()).toBe("q-c");
    press("k");
    expect(current()).toBe("q-a");
    expect(document.querySelectorAll('[data-testid="decision-panel"]')).toHaveLength(1);
    click(rowEl("q-b"));
    expect(panelQid()).toBe("q-b");
    expect(location.search).toBe("");
    press("o");
    expect(location.pathname + location.search).toBe("/TCK/q?peek=TCK-0002");
    expect($('[data-testid="peek"]')).not.toBeNull();
  });

  // --- the ticket drawer (TCK-srfk) ---

  it("o, Open ticket and the ticket-line id open the drawer with opened-from; the panel stays mounted", async () => {
    await mountInbox();
    const before = history.length;
    click($('[data-testid="q-open-ticket"]'));
    expect(location.pathname + location.search).toBe("/TCK/q?peek=TCK-0002");
    expect(history.length).toBe(before + 1); // one entry pushed
    expect($('[data-testid="peek-from"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe("Ticket · opened from q-b");
    expect(panelQid()).toBe("q-b"); // still live under the drawer
    await waitFor(() => expect($('[data-testid="detail-from-question"]')).not.toBeNull());
    expect($('[data-testid="detail-from-question"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "2 open questions · you are deciding q-b",
    );
    // No backdrop: nothing is dimmed.
    expect($(".backdrop")).toBeNull();
    // ✕ closes it.
    click($('[data-testid="peek-close"]'));
    expect($('[data-testid="peek"]')).toBeNull();
    // The ticket-line id opens it too (on the selected question's ticket).
    press("j");
    click($('[data-testid="inbox-panel"] [data-testid="q-ticket-id"]'));
    expect($('[data-testid="peek"]')).not.toBeNull();
    expect($('[data-testid="peek-from"]')?.textContent).toContain("q-a");
    expect(new URLSearchParams(location.search).get("peek")).toBe("TCK-0001");
    expect(new URLSearchParams(location.search).get("q")).toBe("q-a"); // the inbox's own params stay
  });

  it("Esc closes the drawer and returns focus to the opener; a second Esc is the inbox's (a no-op)", async () => {
    await mountInbox();
    const opener = $('[data-testid="q-open-ticket"]')!;
    opener.focus();
    click(opener);
    expect($('[data-testid="peek"]')).not.toBeNull();
    // Focus wanders into the drawer.
    $('[data-testid="peek-full"]')!.focus();
    const first = press("Escape");
    expect(first.defaultPrevented).toBe(true);
    expect($('[data-testid="peek"]')).toBeNull();
    expect(document.activeElement).toBe(opener);
    const second = press("Escape");
    expect(second.defaultPrevented).toBe(false);
    expect(location.pathname).toBe("/TCK/q");
  });

  it("Back (popstate without ?peek=) closes the drawer", async () => {
    await mountInbox();
    press("o");
    expect($('[data-testid="peek"]')).not.toBeNull();
    history.replaceState(null, "", "/TCK/q");
    window.dispatchEvent(new PopStateEvent("popstate"));
    flushSync();
    expect($('[data-testid="peek"]')).toBeNull();
  });

  it("panel and inbox keys are suspended while focus is inside the drawer", async () => {
    await mountInbox();
    press("o");
    const inside = $('[data-testid="peek-full"]')!;
    const pressIn = (key: string): KeyboardEvent => {
      const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
      inside.dispatchEvent(event);
      flushSync();
      return event;
    };
    expect(pressIn("1").defaultPrevented).toBe(false); // no option chosen
    expect($('[data-testid="inbox-panel"] [aria-checked="true"]')).toBeNull();
    expect(pressIn("j").defaultPrevented).toBe(false); // the selection stays
    expect(current()).toBe("q-b");
    // From outside, the panel's keys still work.
    press("1");
    expect($('[data-testid="inbox-panel"] [data-card="1"]')?.getAttribute("aria-checked")).toBe("true");
  });

  it("a decision strikes the row in place, offers undo, and advances after 600 ms", async () => {
    vi.useFakeTimers();
    await mountInbox();
    click($('[data-testid="inbox-panel"] [data-card="1"]'));
    click($('[data-testid="q-decide"]'));
    await elapse(50);
    expect(sent.map((one) => `${one.method} ${one.path}`)).toEqual(["POST /api/tasks/TCK-0002/questions/q-b/approve"]);
    expect(rowEl("q-b").getAttribute("data-done")).toBe("true");
    expect(rowEl("q-b").classList.contains("done")).toBe(true);
    expect(rowIds()).toEqual(["q-b", "q-a", "q-c"]); // stays in place
    expect($('[data-testid="undo-toast"]')?.textContent).toContain("Decided “first” on TCK-0002");
    expect(current()).toBe("q-b"); // not yet
    await elapse(600);
    expect(current()).toBe("q-a");
    expect(panelQid()).toBe("q-a");
    // A struck row still opens: its decided state.
    click(rowEl("q-b"));
    expect($('[data-testid="q-status-decided"]')?.textContent).toContain("first");
  });

  it("a pointer move inside the 600 ms cancels the advance", async () => {
    vi.useFakeTimers();
    await mountInbox();
    click($('[data-testid="inbox-panel"] [data-card="2"]'));
    click($('[data-testid="q-decide"]'));
    await elapse(50);
    click(rowEl("q-c"));
    await elapse(800);
    expect(current()).toBe("q-c");
  });

  it("u undoes the decision through the inverse plan and returns to the question", async () => {
    vi.useFakeTimers();
    await mountInbox();
    click($('[data-testid="inbox-panel"] [data-card="1"]'));
    click($('[data-testid="q-decide"]'));
    await elapse(700);
    expect(current()).toBe("q-a");
    expect(press("u").defaultPrevented).toBe(true);
    await elapse(50);
    expect(sent.at(-1)).toMatchObject({ method: "DELETE", path: "/api/tasks/TCK-0002/questions/q-b/approve" });
    expect(current()).toBe("q-b");
    expect(rowEl("q-b").getAttribute("data-done")).toBeNull();
    expect($('[data-testid="undo-toast"]')).toBeNull();
  });

  it("the last decision shows Nothing to decide, with the waiting count and its button", async () => {
    vi.useFakeTimers();
    inboxRows = inboxRows.filter((one) => one.id !== "q-a" && one.id !== "q-c");
    await mountInbox();
    click($('[data-testid="inbox-panel"] [data-card="1"]'));
    click($('[data-testid="q-decide"]'));
    await elapse(50);
    expect($('[data-testid="nothing-to-decide"]')).toBeNull(); // the struck row shows first
    await elapse(600);
    const empty = $('[data-testid="nothing-to-decide"]')!;
    expect(empty.textContent).toContain("Nothing to decide in TCK");
    expect($('[data-testid="nothing-waiting"]')?.textContent).toBe("4 questions are waiting on the agent.");
    expect(empty.textContent).toContain("New questions appear here as agents ask them.");
    expect($('[data-testid="inbox-empty"]')).toBeNull(); // the loop sentence is for a project with none
    click($('[data-testid="nothing-show-waiting"]'));
    expect($('[data-testid="inbox-tab-waiting"]')?.getAttribute("aria-selected")).toBe("true");
    expect(location.search).toBe("?tab=waiting");
  });

  it("Waiting on agent: the answered and the flagged, with the outcome, its date and the waiting time", async () => {
    await mountInbox();
    click($('[data-testid="inbox-tab-waiting"]'));
    expect(rowIds()).toEqual(["q-d", "q-e", "q-f"]);
    expect(current()).toBe("q-d");
    const clarify = $('[data-testid="inbox-item"][data-qid="q-d"]')!;
    expect(clarify.querySelector('[data-testid="inbox-clarify-meta"]')?.textContent).toContain("asked for more context");
    expect(clarify.querySelector('[data-testid="inbox-clarify-note"]')?.textContent.trim()).toBe("Which beta?");
    expect(clarify.querySelector('[data-testid="inbox-close-open"]')).toBeNull(); // resolve refuses an open question
    expect($('[data-testid="q-status-clarify"]')).not.toBeNull(); // the panel: Withdraw
    const free = $('[data-testid="inbox-item"][data-qid="q-e"]')!;
    expect(free.querySelector('[data-testid="q-outcome-answer"]')?.textContent.trim()).toBe("Only the owner's phone.");
    expect(free.querySelector('[data-testid="q-outcome-date"]')?.textContent).toBe(localDate("2026-08-24T14:10:00Z"));
    expect(free.querySelector('[data-testid="q-outcome-waiting"]')?.textContent).toBe(`· waiting ${ageOf("2026-08-24T14:10:00Z")}`);
    const pick = $('[data-testid="inbox-item"][data-qid="q-f"]')!;
    expect(pick.querySelector('[data-testid="q-outcome-option"]')?.textContent?.replace(/\s+/g, " ")).toContain("Option 1 · first");
    expect(location.search).toBe("?tab=waiting"); // the first row: no q
  });

  it("the closed-ticket chip counts and filters; Close question confirms first, then resolves", async () => {
    await mountInbox();
    expect($('[data-testid="inbox-closed-chip"]')).toBeNull(); // To decide has none
    click($('[data-testid="inbox-tab-waiting"]'));
    const chip = $('[data-testid="inbox-closed-chip"]')!;
    expect(chip.textContent).toBe("1 on a closed ticket");
    click(chip);
    expect(chip.getAttribute("aria-pressed")).toBe("true");
    expect(rowIds()).toEqual(["q-e"]);
    expect($('[data-testid="inbox-group-status"]')?.textContent).toContain("done");
    expect(location.search).toBe("?tab=waiting&closed=1");
    const item = $('[data-testid="inbox-item"][data-qid="q-e"]')!;
    expect(item.querySelector('[data-testid="inbox-closed-warning"]')?.textContent).toBe(
      "The ticket is done but the question was never resolved.",
    );
    click(item.querySelector('[data-testid="inbox-close-open"]'));
    const confirmBox = $('[data-testid="inbox-close-confirm"]')!;
    expect(confirmBox.textContent?.replace(/\s+/g, " ")).toContain(
      "Close q-e without the agent resolving it? Your answer stays on the ticket, but no agent will be asked to act on it.",
    );
    click($('[data-testid="inbox-close-cancel"]'));
    expect($('[data-testid="inbox-close-confirm"]')).toBeNull();
    expect(sent).toEqual([]);
    click(item.querySelector('[data-testid="inbox-close-open"]'));
    click($('[data-testid="inbox-close-confirm-yes"]'));
    await waitFor(() => expect(sent.map((one) => `${one.method} ${one.path}`)).toEqual(["POST /api/tasks/TCK-0003/questions/q-e/resolve"]));
    await waitFor(() => expect(rowIds()).not.toContain("q-e"));
  });

  it("?q= restores the selection and its tab; a legacy id resolves through was", async () => {
    inboxRows[2]!.was = "q-000045";
    navigate("/TCK/q?q=q-000045");
    await mountInbox();
    expect(current()).toBe("q-c");
    expect(location.search).toBe("?q=q-c");
    teardown();
    resetQueries();
    navigate("/TCK/q?q=q-f");
    await mountInbox();
    expect($('[data-testid="inbox-tab-waiting"]')?.getAttribute("aria-selected")).toBe("true");
    expect(current()).toBe("q-f");
    teardown();
    resetQueries();
    navigate("/TCK/q?tab=waiting&closed=1");
    await mountInbox();
    expect(rowIds()).toEqual(["q-e"]);
  });

  it("an empty project shows Nothing to decide and the loop-teaching sentence verbatim", async () => {
    inboxRows = [];
    const harness = mountInto(Questions, { code: "TCK", feed: new ProjectFeed() });
    teardown = harness.destroy;
    await waitFor(() => expect($('[data-testid="inbox-empty"]')).not.toBeNull());
    expect($('[data-testid="nothing-to-decide"]')?.textContent).toContain("Nothing to decide in TCK");
    expect($('[data-testid="nothing-show-waiting"]')).toBeNull();
    // textContent whitespace follows the template's line wrapping —
    // normalize before comparing against the spec's copy.
    const text = ($('[data-testid="inbox-empty"]')?.textContent ?? "").replace(/\s+/g, " ").trim();
    expect(text).toContain("No open questions. When your coding agent needs a decision, it runs");
    expect(text).toContain("ticket task <ID> question add");
    expect(text).toContain("questions land here, you approve a suggestion or write an answer, and the agent picks it up with");
    expect(text).toContain("ticket task <ID> question list --status answered");
    expect($('[data-testid="inbox-list"]')).toBeNull();
  });

  it("SSE refetches never move the selection: a new question joins the list in place", async () => {
    await mountInbox();
    press("j");
    expect(current()).toBe("q-a");
    inboxRows.push(row("q-g", "TCK-0003", { blocking: true }));
    invalidate("/api/questions");
    await waitFor(() => expect(rowIds()).toEqual(["q-b", "q-g", "q-a", "q-c"]));
    expect(current()).toBe("q-a");
  });

  it("a soft-deleted ticket's group carries the deleted chip, and its panel is read-only", async () => {
    inboxRows = [row("q-a", "TCK-0001", { ticket_deleted: true })];
    await mountInbox();
    const chips = document.querySelectorAll('[data-testid="inbox-deleted-chip"]');
    expect(chips).toHaveLength(1);
    expect(chips[0]?.closest('[data-testid="inbox-group"]')?.getAttribute("data-ticket")).toBe("TCK-0001");
    expect($('[data-testid="q-decide-row"]')).toBeNull();
  });

  it("the nav badge is the To decide count: open questions not flagged for clarification", async () => {
    inboxRows = inboxRows.filter((one) => one.status === "open"); // the badge's status=open query
    const harness = mountInto(QuestionsBadge, { code: "TCK" });
    teardown = harness.destroy;
    await waitFor(() => expect($('[data-testid="nav-questions-badge"]')?.textContent).toBe("3"));
    expect($('[data-testid="nav-questions-badge"]')?.getAttribute("title")).toBe("3 questions to decide");
  });

  it("TCK-czk2: an answer or a clarify note alone brings its ticket's assets; the rows stay in the line", async () => {
    inboxRows = [
      row("q-a", "TCK-0001", { status: "answered", answer: { date: "2026-08-24T14:10:00Z", text: "So: ![s](assets/shot.png)" } }),
      row("q-b", "TCK-0002", { clarify: { note: "[this one](assets/shot.png)?", date: "2026-08-24T14:10:00Z" } }),
      row("q-c", "TCK-0003", { question: "plain words" }),
    ];
    const requested: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const path = apiUrl(input).pathname;
        requested.push(path);
        const ticket = /\/tasks\/(TCK-000[12])\/assets$/.exec(path)?.[1];
        if (ticket !== undefined) return ok({ assets: [assetRow("a-000007", "shot.png", ticket)] });
        return inboxFetch(input, init);
      }),
    );
    await mountInbox();
    click($('[data-testid="inbox-tab-waiting"]'));
    const item = (qid: string): HTMLElement => $(`[data-testid="inbox-item"][data-qid="${qid}"]`)!;
    await waitFor(() => expect(item("q-a").querySelector('[data-testid="q-outcome-answer"] img.md-asset')).not.toBeNull());
    expect(item("q-a").querySelector('[data-testid="q-outcome-answer"] img')?.getAttribute("src")).toBe(
      "/api/projects/TCK/tasks/TCK-0001/assets/a-000007?v=00000000",
    );
    await waitFor(() =>
      expect(item("q-b").querySelector('[data-testid="inbox-clarify-note"] a.md-asset-chip')?.textContent).toBe("this one"),
    );
    expect(requested.filter((path) => path.endsWith("/assets")).sort()).toEqual([
      "/api/tasks/TCK-0001/assets",
      "/api/tasks/TCK-0002/assets",
    ]);
    // The panel beside the list shows the same answer in full.
    expect($('[data-testid="inbox-panel"] [data-testid="q-decided-note"] img.md-asset')).not.toBeNull();
  });

  it("asset images resolve per ticket; the asset list is fetched only for rows that mention assets/ (TCK-hg07)", async () => {
    inboxRows = [
      row("q-a", "TCK-0001", { question: "Pick ![shot](assets/shot.png)", context: null }),
      row("q-b", "TCK-0002", { question: "plain words" }),
    ];
    const requested: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const path = apiUrl(input).pathname;
        requested.push(path);
        if (path.endsWith("/tasks/TCK-0001/assets")) {
          return ok({ assets: [assetRow("a-000007", "shot.png", "TCK-0001")] });
        }
        return inboxFetch(input, init);
      }),
    );
    await mountInbox();
    const img = (): HTMLImageElement | null => $('[data-testid="inbox-row"][data-qid="q-a"] [data-testid="inbox-row-question"] img') as HTMLImageElement | null;
    await waitFor(() => expect(img()).not.toBeNull());
    expect(img()?.getAttribute("src")).toBe("/api/projects/TCK/tasks/TCK-0001/assets/a-000007?v=00000000");
    expect(requested.filter((path) => path.endsWith("/assets"))).toEqual(["/api/tasks/TCK-0001/assets"]);
  });
});
