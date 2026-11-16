// The Q&A surfaces (TCK-0027): the pure helpers (grouping/order, the
// approve guard matrix, overwrite-confirm, badge count, excerpt/age,
// deep-link params) plus the Detail Questions tab flows over jsdom —
// approve/refetch, the guard error surfaced verbatim, multi-approve,
// answer overwrite confirm, the guarded force-resolve, answered collapse,
// resolved chips, and the focus-pulse deep link. The browser half (THE
// LOOP with a real CLI) lives in e2e/questions.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import Detail from "../src/routes/Detail.svelte";
import Questions from "../src/routes/Questions.svelte";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { AssetRow, QuestionView, Ticket } from "../src/api/types.ts";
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
  isApprovable,
  isUndoable,
  openQuestionCount,
  outcomeOf,
  parseQuestionsParams,
  resolveFocusQid,
  shouldConfirmAnswerOverwrite,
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

describe("isApprovable (the guard matrix mirrored client-side)", () => {
  const suggestions = [{ text: "A", approved: false }, { text: "B", approved: true }];

  it("allows unapproved rows on open and answered questions", () => {
    expect(isApprovable(view({ status: "open", suggestions }), 0)).toBe(true);
    expect(isApprovable(view({ status: "answered", suggestions }), 0)).toBe(true);
  });

  it("refuses resolved questions (terminal) and already-approved rows", () => {
    expect(isApprovable(view({ status: "resolved", suggestions }), 0)).toBe(false);
    expect(isApprovable(view({ status: "answered", suggestions }), 1)).toBe(false);
    expect(isApprovable(view({ status: "open", suggestions: [] }), 3)).toBe(false);
  });
});

describe("isUndoable (TCK-6cbv: withdraw an approval before resolve)", () => {
  const suggestions = [{ text: "A", approved: false }, { text: "B", approved: true }];

  it("offers Undo on approved rows of unresolved questions only", () => {
    expect(isUndoable(view({ status: "answered", suggestions }), 1)).toBe(true);
    expect(isUndoable(view({ status: "answered", suggestions }), 0)).toBe(false);
    expect(isUndoable(view({ status: "resolved", suggestions }), 1)).toBe(false);
    expect(isUndoable(view({ status: "open", suggestions: [] }), 0)).toBe(false);
  });
});

describe("shouldConfirmAnswerOverwrite", () => {
  it("confirms only when an answer exists AND the draft changes it", () => {
    expect(shouldConfirmAnswerOverwrite(null, "new")).toBe(false);
    expect(shouldConfirmAnswerOverwrite("old", "old")).toBe(false); // identical: no-op
    expect(shouldConfirmAnswerOverwrite("old", "new")).toBe(true);
  });
});

describe("badge + inbox row math", () => {
  it("openQuestionCount counts only open rows", () => {
    const rows = [
      { ...view({ id: "q-1", status: "open" }), ticket: "TCK-0001", ticket_title: "a", ticket_deleted: false },
      { ...view({ id: "q-2", status: "answered" }), ticket: "TCK-0001", ticket_title: "a", ticket_deleted: false },
      { ...view({ id: "q-3", status: "open" }), ticket: "TCK-0002", ticket_title: "b", ticket_deleted: false },
    ];
    expect(openQuestionCount(rows)).toBe(2);
    expect(openQuestionCount([])).toBe(0);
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
    created_at: "2026-08-24T12:00:00Z",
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
        deleted: false,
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
    expect(open?.querySelector('[data-testid="q-question"]')).toBeTruthy(); // expanded
    // TCK-0099: one Approve per approvable row (TCK-0042's radios + one
    // submit are gone); the text is inert.
    expect(open?.querySelectorAll('[data-testid="q-option-approve"]')).toHaveLength(2);
    expect(open?.querySelector('[data-testid="question-approve"]')).toBeNull();

    const answered = target.querySelector(
      '[data-testid="question-card"][data-qid="q-000002"]',
    ) as HTMLElement;
    expect(answered?.getAttribute("data-status")).toBe("answered");
    expect(answered?.querySelector('[data-testid="q-question"]')).toBeNull(); // collapsed
    (answered?.querySelector('[data-testid="question-expand"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (!answered.querySelector('[data-testid="q-question"]')) throw new Error("not expanded");
    });
    // The answered block: ✓ suggestion, answer blockquote, guarded resolve.
    expect(answered.querySelector('[data-testid="q-option-approved"]')).toBeTruthy();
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

  it("approve is one click per option section; clicking the text never commits (TCK-0099)", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="q-option-approve"]')) throw new Error("not loaded");
    });
    // The suggestion TEXT is inert (TCK-0042's guard survives): no POST.
    (target.querySelector('[data-testid="q-option"][data-idx="1"] [data-testid="q-option-title"]') as HTMLElement).click();
    flushSync();
    expect(posts.filter((post) => post.path.endsWith("/approve"))).toHaveLength(0);

    const approve = target.querySelector(
      '[data-qid="q-000001"] [data-testid="q-option-approve"][data-idx="1"]',
    ) as HTMLButtonElement;
    expect(approve.textContent?.trim()).toBe("✓ Approve option 2"); // TCK-7v8m: the option's own button
    approve.click();
    await waitFor(() => {
      if (posts.filter((post) => post.path.endsWith("/approve")).length !== 1) throw new Error("no POST");
    });
    expect(posts.find((post) => post.path.endsWith("/approve"))?.body).toBe(
      JSON.stringify({ suggestion: 2 }),
    );
    // The refetch lands the question in the ANSWERED group — and the card
    // STAYS expanded across the regroup so the ✓ state is visible (the
    // ticket's acceptance: "approve buttons show ✓ state").
    await waitFor(() => {
      const card = target.querySelector('[data-testid="question-card"][data-qid="q-000001"]');
      if (card?.getAttribute("data-status") !== "answered") throw new Error("not answered");
    });
    const card = target.querySelector(
      '[data-testid="question-card"][data-qid="q-000001"]',
    ) as HTMLElement;
    expect(card.querySelector('[data-testid="q-question"]')).toBeTruthy();
    expect(card.querySelector('[data-testid="q-option-approved"]')).toBeTruthy();
  });

  it("surfaces the re-approve guard error VERBATIM (the house envelope message)", async () => {
    approveShouldFailWith =
      "suggestion 1 of question q-000001 is already approved (multi-select is legal — pick another, 1..=2)";
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="q-option-approve"]')) throw new Error("not loaded");
    });
    (target.querySelector('[data-testid="q-option-approve"]') as HTMLButtonElement).click();
    await waitFor(() => {
      const error = target.querySelector('[data-testid="q-error"]');
      if (!error?.textContent?.includes("already approved")) throw new Error("no error");
    });
    expect(target.querySelector('[data-testid="q-error"]')?.textContent).toContain(
      "multi-select is legal",
    );
  });

  it("multi-approve: a second, DIFFERENT suggestion stays legal", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="q-option-approve"]')) throw new Error("not loaded");
    });
    // First approve moves it to answered; the card stays expanded (the
    // local-mutation rule), so the second, DIFFERENT row is right there.
    const approve = (idx: string): HTMLButtonElement =>
      target.querySelector(
        `[data-qid="q-000001"] [data-testid="q-option-approve"][data-idx="${idx}"]`,
      )!;
    approve("0").click();
    await waitFor(() => {
      const card = target.querySelector('[data-testid="question-card"][data-qid="q-000001"]');
      if (card?.getAttribute("data-status") !== "answered") throw new Error("not answered");
    });
    await waitFor(() => {
      if (!approve("1")) throw new Error("second approve missing");
    });
    approve("1").click();
    await waitFor(() => {
      const card = target.querySelector('[data-testid="question-card"][data-qid="q-000001"]');
      const marks = card?.querySelectorAll('[data-testid="q-option-approved"]');
      if (marks?.length !== 2) throw new Error("both not approved");
    });
    expect(posts.filter((post) => post.path.endsWith("/approve"))).toHaveLength(2);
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

  it("asset images resolve in the question text and suggestions (TCK-hg07)", async () => {
    detailAssets = [assetRow("a-000001", "pic.png"), assetRow("a-000002", "alt.png")];
    world.open[0]!.question = "Which layout? ![now](assets/pic.png)";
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
    expect(text()?.getAttribute("src")).toBe("/api/projects/QA/tasks/QA-0001/assets/a-000001");
    expect(text()?.className).toBe("md-img");
    const row = target.querySelector('[data-qid="q-000001"] [data-testid="q-option"][data-idx="0"]')!;
    expect(row.querySelector("img")?.getAttribute("src")).toBe("/api/projects/QA/tasks/QA-0001/assets/a-000002");
  });

  it("answer composer is prefilled and overwrites only behind the confirm", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-testid="question-expand"][data-qid="q-000002"]')) {
        throw new Error("not loaded");
      }
    });
    (target.querySelector('[data-testid="question-expand"][data-qid="q-000002"]') as HTMLButtonElement).click();
    const area = (): HTMLTextAreaElement =>
      target.querySelector('[data-qid="q-000002"] [data-testid="q-answer-text"]')!;
    await waitFor(() => {
      if (area()?.value !== "went with yes") throw new Error("not prefilled");
    });

    // Decline the confirm: no POST, the answer stands.
    confirmState.next = false;
    area().value = "changed my mind";
    area().dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    (target.querySelector('[data-qid="q-000002"] [data-testid="q-answer-send"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (confirmState.count !== 1) throw new Error("no confirm");
    });
    expect(posts.filter((post) => post.path.endsWith("/answer"))).toHaveLength(0);

    // Accept: the overwrite lands.
    confirmState.next = true;
    (target.querySelector('[data-qid="q-000002"] [data-testid="q-answer-send"]') as HTMLButtonElement).click();
    await waitFor(() => {
      if (posts.filter((post) => post.path.endsWith("/answer")).length !== 1) throw new Error("no POST");
    });
    expect(posts.find((post) => post.path.endsWith("/answer"))?.body).toBe(
      JSON.stringify({ text: "changed my mind" }),
    );
  });

  it("a fresh open answer needs no confirm; empty text never POSTs", async () => {
    const target = mountDetail("?tab=questions");
    await waitFor(() => {
      if (!target.querySelector('[data-qid="q-000001"] [data-testid="q-answer-text"]')) {
        throw new Error("not loaded");
      }
    });
    const save = target.querySelector('[data-qid="q-000001"] [data-testid="q-answer-send"]') as HTMLButtonElement;
    save.click();
    await waitFor(() => {
      const error = target.querySelector('[data-qid="q-000001"] [data-testid="q-error"]');
      if (!error?.textContent?.includes("empty answer text")) throw new Error("no empty guard");
    });
    expect(posts.filter((post) => post.path.endsWith("/answer"))).toHaveLength(0);

    const area = target.querySelector('[data-qid="q-000001"] [data-testid="q-answer-text"]') as HTMLTextAreaElement;
    area.value = "free answer";
    area.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    save.click();
    await waitFor(() => {
      if (posts.filter((post) => post.path.endsWith("/answer")).length !== 1) throw new Error("no POST");
    });
    expect(confirmState.count).toBe(0); // no existing answer → no confirm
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

// --- the inbox route over jsdom -----------------------------------------------------

describe("the inbox route", () => {
  it("aggregates the mocked API: order, join fields, ages, statuses", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        ok({
          rows: [
            {
              ...view({ id: "q-000002", status: "answered", question: "second one" }),
              ticket: "TCK-0002",
              ticket_title: "Beta",
              ticket_deleted: false,
            },
            {
              ...view({ id: "q-000001", status: "open", question: "first one" }),
              ticket: "TCK-0001",
              ticket_title: "Alpha",
              ticket_deleted: false,
              ticket_status: "doing",
              ticket_theme: "web-ui",
            },
          ],
          total: 2,
          shown: 2,
        }),
      ),
    );
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    // TCK-0035 Q1: views are segmented — OPEN first, then answered.
    await waitFor(() => {
      if (harness.target.querySelectorAll('[data-testid="inbox-row"]').length !== 1) {
        throw new Error("open rows not rendered");
      }
    });
    const openRow = harness.target.querySelector('[data-testid="inbox-row"]')!;
    expect(openRow.getAttribute("data-qid")).toBe("q-000001"); // oldest first within a view
    expect(openRow.getAttribute("data-status")).toBe("open");
    // TCK-7v8m: every card starts collapsed — the question links to its
    // full page; no decision body until expanded.
    const qlink = openRow.querySelector('[data-testid="inbox-question-link"]') as HTMLAnchorElement;
    expect(qlink.textContent?.trim()).toBe("first one");
    expect(qlink.getAttribute("href")).toBe("/TCK/q/q-000001");
    expect(openRow.querySelector('[data-testid="question-decision"]')).toBeNull();
    // …and the row carries its ticket's status + theme.
    expect(openRow.querySelector('[data-testid="inbox-ticket-status"]')?.textContent?.trim()).toBe("doing");
    expect(openRow.querySelector('[data-testid="inbox-ticket-theme"] [data-testid="theme-chip"]')?.getAttribute("data-slug")).toBe("web-ui");
    // The first open question holds the keyboard focus from the start.
    expect(openRow.getAttribute("data-focused")).toBe("true");
    harness.target.querySelector<HTMLButtonElement>('[data-testid="inbox-view-answered"]')!.click();
    await waitFor(() => {
      if (harness.target.querySelectorAll('[data-testid="inbox-row"]').length !== 1)
        throw new Error("answered rows not rendered");
    });
    const rows = harness.target.querySelectorAll('[data-testid="inbox-row"]');
    expect(rows[0]?.getAttribute("data-qid")).toBe("q-000002");
    expect(rows[0]?.textContent).toContain("Beta");
    expect(rows[0]?.getAttribute("data-status")).toBe("answered");
    const link = rows[0]?.querySelector('[data-testid="inbox-row-link"]') as HTMLAnchorElement;
    expect(link.getAttribute("href")).toBe("/TCK/t/TCK-0002?tab=questions&focus=q-000002");
    expect(harness.target.querySelector('[data-testid="inbox-empty"]')).toBeNull();
  });

  it("TCK-y72z: a collapsed answered card shows its outcome and counts its age from decided, not the ask", async () => {
    const hoursAgo = (hours: number): string => new Date(Date.now() - hours * 3_600_000).toISOString();
    const asked = "2026-10-23T09:00:00Z";
    const rows = [
      {
        ...view({
          id: "q-000001",
          status: "answered",
          date: asked,
          question: "Whose phone?",
          suggestions: [
            { text: "Any phone", approved: false },
            { text: "Owner only", approved: false },
          ],
          answer: { date: hoursAgo(5), text: "Only the owner's own phone for now." },
          decided: hoursAgo(5),
          answered_by: "Boyd",
        }),
        ticket: "TCK-0001",
        ticket_title: "Alpha",
        ticket_deleted: false,
      },
      {
        ...view({
          id: "q-000002",
          status: "answered",
          date: asked,
          question: "Which store?",
          suggestions: [
            { text: "SQLite", approved: false },
            { text: "**Postgres**", approved: true },
          ],
          decided: hoursAgo(2),
        }),
        ticket: "TCK-0002",
        ticket_title: "Beta",
        ticket_deleted: false,
      },
    ];
    vi.stubGlobal("fetch", vi.fn(async () => ok({ rows, total: 2, shown: 2 })));
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    await waitFor(() => {
      if (!harness.target.querySelector('[data-testid="inbox-view-answered"]')) throw new Error("not loaded");
    });
    harness.target.querySelector<HTMLButtonElement>('[data-testid="inbox-view-answered"]')!.click();
    await waitFor(() => {
      if (harness.target.querySelectorAll('[data-testid="inbox-row"]').length !== 2) throw new Error("no rows");
    });
    const free = harness.target.querySelector('[data-testid="inbox-row"][data-qid="q-000001"]') as HTMLElement;
    const picked = harness.target.querySelector('[data-testid="inbox-row"][data-qid="q-000002"]') as HTMLElement;
    // Collapsed: no decision body, but the outcome shows.
    expect(free.querySelector('[data-testid="question-decision"]')).toBeNull();
    const freeOutcome = free.querySelector('[data-testid="q-outcome"]') as HTMLElement;
    expect(freeOutcome.getAttribute("data-kind")).toBe("free");
    expect(freeOutcome.querySelector('[data-testid="q-outcome-answer"]')?.textContent).toBe(
      "“Only the owner's own phone for now.”",
    );
    expect(freeOutcome.textContent).toContain("free-text answer");
    expect(freeOutcome.querySelector('[data-testid="q-outcome-meta"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "answered 5h ago · by Boyd",
    );
    const pickedOutcome = picked.querySelector('[data-testid="q-outcome"]') as HTMLElement;
    expect(pickedOutcome.getAttribute("data-kind")).toBe("options");
    const option = pickedOutcome.querySelector('[data-testid="q-outcome-option"]') as HTMLElement;
    expect(option.getAttribute("data-n")).toBe("2");
    expect(option.textContent?.replace(/\s+/g, " ").trim()).toBe("✓ Option 2 · Postgres");
    expect(option.querySelector("strong")?.textContent).toBe("Postgres"); // inline markdown
    expect(pickedOutcome.querySelector('[data-testid="q-outcome-date"]')?.textContent).toBe("2h ago");
    // The header age counts from the decision, never from the ask.
    expect(free.querySelector('[data-testid="inbox-age"]')?.textContent).toBe("5h");
    expect(picked.querySelector('[data-testid="inbox-age"]')?.textContent).toBe("2h");
    expect(picked.querySelector('[data-testid="inbox-age"]')?.getAttribute("title")).toBe(
      absoluteStamp(rows[1]!.decided!),
    );
    expect(harness.target.textContent).not.toContain(ageOf(asked));
  });

  it("asset images resolve per ticket; the asset list is fetched only for rows that mention assets/ (TCK-hg07)", async () => {
    const rows = [
      {
        ...view({ id: "q-000001", status: "open", question: "Pick ![shot](assets/shot.png)" }),
        ticket: "TCK-0001",
        ticket_title: "Alpha",
        ticket_deleted: false,
      },
      {
        ...view({ id: "q-000002", status: "open", question: "plain words" }),
        ticket: "TCK-0002",
        ticket_title: "Beta",
        ticket_deleted: false,
      },
    ];
    const requested: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        const path = apiUrl(input).pathname;
        requested.push(path);
        if (path.endsWith("/tasks/TCK-0001/assets")) {
          return ok({ assets: [assetRow("a-000007", "shot.png", "TCK-0001")] });
        }
        return ok({ rows, total: 2, shown: 2 });
      }),
    );
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    const img = (): HTMLImageElement | null =>
      harness.target.querySelector('[data-qid="q-000001"] [data-testid="inbox-question-link"] img');
    await waitFor(() => {
      if (!img()) throw new Error("asset image not resolved");
    });
    expect(img()?.getAttribute("src")).toBe("/api/projects/TCK/tasks/TCK-0001/assets/a-000007");
    expect(requested.filter((path) => path.endsWith("/assets"))).toEqual(["/api/tasks/TCK-0001/assets"]);
  });

  it("the row body toggles expansion; the link never does (TCK-0054)", async () => {
    const row = {
      ...view({ id: "q-000001", status: "open", question: "toggle me" }),
      ticket: "TCK-0001",
      ticket_title: "Toggle host",
      ticket_deleted: false,
    };
    vi.stubGlobal("fetch", vi.fn(async () => ok({ rows: [row], total: 1, shown: 1 })));
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    await waitFor(() => {
      if (!harness.target.querySelector('[data-testid="inbox-row"]')) throw new Error("no row");
    });
    const rowEl = harness.target.querySelector('[data-testid="inbox-row"]') as HTMLElement;
    const expanded = (): Element | null => rowEl.querySelector('[data-testid="question-decision"]');
    expect(expanded()).toBeNull(); // TCK-7v8m: every card starts collapsed

    // The title span toggles…
    (rowEl.querySelector(".title") as HTMLElement).click();
    flushSync();
    expect(expanded()).toBeTruthy();
    (rowEl.querySelector(".title") as HTMLElement).click();
    flushSync();
    expect(expanded()).toBeNull();
    // …and the arrow button still toggles EXACTLY once (the header's
    // bubbled click skips a/button targets).
    (rowEl.querySelector("button.expand") as HTMLButtonElement).click();
    flushSync();
    expect(expanded()).toBeTruthy();

    // Fold via the body, expand again, then hit the deep link: navigation
    // must not flip expansion.
    (rowEl.querySelector(".title") as HTMLElement).click();
    flushSync();
    (rowEl.querySelector(".title") as HTMLElement).click();
    flushSync();
    expect(expanded()).toBeTruthy();
    const link = rowEl.querySelector('[data-testid="inbox-row-link"]') as HTMLAnchorElement;
    link.addEventListener("click", (event) => event.preventDefault()); // no jsdom navigation
    link.click();
    flushSync();
    expect(expanded()).toBeTruthy();
  });

  /** TCK-0100: a two-question inbox whose POSTs flip the approved row to
   * answered (the refetch drops it from the open view); `third` appends a
   * third question (the mid-list focus handover). */
  function interactiveInbox(third = false): { posts: Array<{ path: string; body: string }> } {
    const localPosts: Array<{ path: string; body: string }> = [];
    const make = (id: string, ticket: string, question: string) => ({
      ...view({
        id,
        status: "open",
        question,
        suggestions: [
          { text: "first `option`", approved: false },
          { text: "second option", approved: false },
        ],
      }),
      ticket,
      ticket_title: `Host of ${id}`,
      ticket_deleted: false,
    });
    const rows = [make("q-000009", "TCK-0009", "pick one"), make("q-000010", "TCK-0010", "and this")];
    if (third) rows.push(make("q-000011", "TCK-0011", "and the last"));
    const answered = new Set<string>();
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = apiUrl(input);
        if (init?.method === "POST") {
          localPosts.push({ path: url.pathname, body: String(init.body) });
          const qid = url.pathname.split("/")[5]!;
          answered.add(qid);
          const row = rows.find((entry) => entry.id === qid)!;
          return ok({ ...row, status: "answered" });
        }
        if (url.pathname === "/api/themes") return ok([]);
        const live = rows.filter((row) => !answered.has(row.id));
        return ok({ rows: live, total: live.length, shown: live.length });
      }),
    );
    return { posts: localPosts };
  }

  function press(key: string): void {
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    flushSync();
  }

  it("TCK-0100: an expanded card approves each option in one click on its own button; the text never commits", async () => {
    const { posts: localPosts } = interactiveInbox();
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    await waitFor(() => {
      if (harness.target.querySelectorAll('[data-testid="inbox-option"]').length !== 4) {
        throw new Error("option titles not listed");
      }
    });
    const rowEl = harness.target.querySelector('[data-testid="inbox-row"][data-qid="q-000009"]')!;
    // The collapsed card lists the option titles — inline markdown.
    const title = rowEl.querySelector('[data-testid="inbox-option"][data-idx="0"]')!;
    expect(title.querySelector("code")?.textContent).toBe("option");
    expect(title.textContent).not.toContain("`");
    (rowEl.querySelector("button.expand") as HTMLButtonElement).click();
    flushSync();
    const first = rowEl.querySelector('[data-testid="q-option"][data-idx="0"]')!;
    // A click on the option TEXT is inert (the mis-click case).
    (first.querySelector('[data-testid="q-option-title"]') as HTMLElement).click();
    flushSync();
    expect(localPosts).toHaveLength(0);

    // The second option's Approve commits exactly that option.
    rowEl.querySelector<HTMLButtonElement>('[data-testid="q-option-approve"][data-idx="1"]')!.click();
    await waitFor(() => {
      if (localPosts.length !== 1) throw new Error("no POST");
    });
    expect(localPosts[0]?.path).toBe("/api/tasks/TCK-0009/questions/q-000009/approve");
    expect(localPosts[0]?.body).toBe(JSON.stringify({ suggestion: 2 }));
    // The refetch moves it out of the open view; the focus hands over to
    // the next question.
    await waitFor(() => {
      if (harness.target.querySelector('[data-testid="inbox-row"][data-qid="q-000009"]')) {
        throw new Error("still open");
      }
    });
    expect(
      harness.target.querySelector('[data-testid="inbox-row"][data-qid="q-000010"]')?.getAttribute("data-focused"),
    ).toBe("true");
  });

  it("TCK-0100: keyboard — j/k move, a digit only PICKS, Enter approves the pick, Esc drops it", async () => {
    const { posts: localPosts } = interactiveInbox();
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    const row = (qid: string) => harness.target.querySelector(`[data-testid="inbox-row"][data-qid="${qid}"]`)!;
    await waitFor(() => {
      if (row("q-000009")?.getAttribute("data-focused") !== "true") throw new Error("no initial focus");
    });
    press("j");
    expect(row("q-000010").getAttribute("data-focused")).toBe("true");
    expect(row("q-000009").getAttribute("data-focused")).toBeNull();
    press("j"); // clamped at the last row
    expect(row("q-000010").getAttribute("data-focused")).toBe("true");
    press("k");
    expect(row("q-000009").getAttribute("data-focused")).toBe("true");

    // A digit picks — visibly — and sends nothing.
    press("2");
    // (the pick expands the card to show it)
    const picked = (): Element => row("q-000009").querySelector('[data-testid="q-option"][data-idx="1"]')!;
    expect(picked().getAttribute("data-picked")).toBe("true");
    expect(picked().querySelector('[data-testid="q-pick-hint"]')).toBeTruthy();
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(localPosts).toHaveLength(0);
    // Esc drops the pick; an out-of-range digit picks nothing.
    press("Escape");
    expect(picked().getAttribute("data-picked")).toBeNull();
    press("7");
    expect(row("q-000009").querySelector('[data-picked="true"]')).toBeNull();

    // Pick + Enter approves exactly the picked suggestion.
    press("1");
    press("Enter");
    await waitFor(() => {
      if (localPosts.length !== 1) throw new Error("no POST");
    });
    expect(localPosts[0]?.path).toBe("/api/tasks/TCK-0009/questions/q-000009/approve");
    expect(localPosts[0]?.body).toBe(JSON.stringify({ suggestion: 1 }));
  });

  it("approving a mid-list question hands the focus to the row after it, not the top (TCK-0115)", async () => {
    const { posts: localPosts } = interactiveInbox(true);
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    const row = (qid: string) => harness.target.querySelector(`[data-testid="inbox-row"][data-qid="${qid}"]`);
    await waitFor(() => {
      if (row("q-000009")?.getAttribute("data-focused") !== "true") throw new Error("no initial focus");
    });
    press("j");
    expect(row("q-000010")?.getAttribute("data-focused")).toBe("true");
    press("1");
    press("Enter");
    await waitFor(() => {
      if (localPosts.length !== 1) throw new Error("no POST");
    });
    await waitFor(() => {
      if (row("q-000010")) throw new Error("still open");
    });
    expect(row("q-000011")?.getAttribute("data-focused")).toBe("true");
    expect(row("q-000009")?.getAttribute("data-focused")).toBeNull();
  });

  it("TCK-7v8m: Enter (no pick) opens the focused question's page; o its ticket", async () => {
    interactiveInbox();
    navigate("/TCK/q");
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    await waitFor(() => {
      if (!harness.target.querySelector('[data-testid="inbox-row"][data-focused="true"]')) {
        throw new Error("no initial focus");
      }
    });
    press("Enter");
    expect(location.pathname).toBe("/TCK/q/q-000009");
    navigate("/TCK/q");
    press("j");
    press("o");
    expect(location.pathname + location.search).toBe("/TCK/t/TCK-0010?tab=questions&focus=q-000010");
    navigate("/TCK/q");
  });

  it("empty project renders the loop-teaching empty state verbatim", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => ok({ rows: [], total: 0, shown: 0 })),
    );
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    await waitFor(() => {
      if (!harness.target.querySelector('[data-testid="inbox-empty"]')) throw new Error("no empty");
    });
    // textContent whitespace follows the template's line wrapping —
    // normalize before comparing against the spec's copy.
    const text = (harness.target.querySelector('[data-testid="inbox-empty"]')?.textContent ?? "")
      .replace(/\s+/g, " ")
      .trim();
    expect(text).toContain(
      "No open questions. When your coding agent needs a decision, it runs",
    );
    expect(text).toContain("ticket task <ID> question add");
    expect(text).toContain(
      "questions land here, you approve a suggestion or write an answer, and the agent picks it up with",
    );
    expect(text).toContain("ticket task <ID> question list --status answered");
    expect(harness.target.querySelector('[data-testid="inbox-list"]')).toBeNull();
  });

  it("marks soft-deleted tickets' rows with the deleted chip — live rows carry none", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        ok({
          rows: [
            {
              ...view({ id: "q-000001", status: "open", question: "live one" }),
              ticket: "TCK-0001",
              ticket_title: "Live host",
              ticket_deleted: false,
            },
            {
              ...view({ id: "q-000002", status: "answered", question: "on a deleted host" }),
              ticket: "TCK-0002",
              ticket_title: "Gone host",
              ticket_deleted: true,
            },
          ],
          total: 2,
          shown: 2,
        }),
      ),
    );
    const harness = mountInto(Questions, { code: "TCK" });
    teardown = harness.destroy;
    // The deleted host's question is ANSWERED — flip to that view.
    harness.target.querySelector<HTMLButtonElement>('[data-testid="inbox-view-answered"]')!.click();
    await waitFor(() => {
      if (harness.target.querySelectorAll('[data-testid="inbox-row"]').length !== 1) {
        throw new Error("rows not rendered");
      }
    });
    const chips = harness.target.querySelectorAll('[data-testid="inbox-deleted-chip"]');
    expect(chips).toHaveLength(1);
    expect(chips[0]?.textContent).toBe("deleted");
    expect(chips[0]?.closest('[data-testid="inbox-row"]')?.getAttribute("data-qid")).toBe(
      "q-000002",
    );
  });
});
