// TCK-7v8m — the question page and its pieces: the pure walk/advance
// model (lib/questionWalk.ts), the page keys (lib/questionKeys.ts), the
// inbox card's context excerpt, the shared QuestionDecision component,
// and the /:code/q/:qid page mounted in the App shell over a fake API
// (deep link, N of M, advance, All caught up, failures, legacy ids,
// unknown/resolved qids, live updates, the menu-Esc handover). The
// browser half (a real CLI and SSE) lives in e2e/question-page.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import QuestionDecision from "../src/components/QuestionDecision.svelte";
import type { QuestionActions } from "../src/lib/questions.ts";
import { advanceTarget, inboxOrder, walk, walkPosition } from "../src/lib/questionWalk.ts";
import { questionKey, type QuestionKeyState } from "../src/lib/questionKeys.ts";
import { absoluteStamp, contextExcerpt, questionPageLink } from "../src/lib/questions.ts";
import { questionDrafts } from "../src/lib/questionDrafts.svelte.ts";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";
import { help } from "../src/lib/help.svelte.ts";
import type { QuestionInboxRow, QuestionView } from "../src/api/types.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, settled, type FakeApi } from "./helpers.ts";

function q(id: string, partial: Partial<QuestionInboxRow> = {}): QuestionInboxRow {
  return {
    id,
    date: "2026-08-24T18:00:00Z",
    status: "open",
    question: `question ${id}`,
    context: null,
    suggestions: [
      { text: "first", approved: false, detail: null, recommended: false },
      { text: "second", approved: false, detail: null, recommended: false },
    ],
    default: null,
    blocking: false,
    multiple: false,
    answer: null,
    clarify: null,
    ticket: "TCK-0001",
    ticket_title: "Host",
    ticket_deleted: false,
    ...partial,
  };
}

// --- the walk ---------------------------------------------------------------------

describe("questionWalk (q-khxrprx: blocking first, then oldest)", () => {
  const rows = [
    q("q-a"),
    q("q-b", { blocking: true }),
    q("q-c", { status: "answered" }),
    q("q-d", { clarify: { note: null, date: "2026-08-24T19:00:00Z" } }),
    q("q-e", { blocking: true }),
    q("q-f"),
  ];

  it("orders blocking first, stable otherwise; the walk drops answered and flagged", () => {
    expect(inboxOrder(rows).map((row) => row.id)).toEqual(["q-b", "q-e", "q-a", "q-c", "q-d", "q-f"]);
    expect(walk(rows).map((row) => row.id)).toEqual(["q-b", "q-e", "q-a", "q-f"]);
  });

  it("positions a walk member as N of M with clamped neighbours", () => {
    expect(walkPosition(rows, "q-b")).toEqual({ n: 1, m: 4, state: "walk", prev: null, next: "q-e" });
    expect(walkPosition(rows, "q-a")).toEqual({ n: 3, m: 4, state: "walk", prev: "q-e", next: "q-f" });
    expect(walkPosition(rows, "q-f")).toMatchObject({ n: 4, prev: "q-a", next: null });
  });

  it("outside the walk: the state instead of N, the nearest members by inbox order", () => {
    expect(walkPosition(rows, "q-c")).toEqual({ n: null, m: 4, state: "answered", prev: "q-a", next: "q-f" });
    expect(walkPosition(rows, "q-d")).toMatchObject({ state: "waiting", prev: "q-a", next: "q-f" });
    // A resolved question is not in the list at all: next is the first member.
    const resolved = q("q-z", { status: "resolved" });
    expect(walkPosition(rows, "q-z", resolved)).toEqual({ n: null, m: 4, state: "resolved", prev: null, next: "q-b" });
    expect(walkPosition([], "q-z")).toEqual({ n: null, m: 0, state: "resolved", prev: null, next: null });
  });

  it("advanceTarget: the next live one after the current, else wrap, else null", () => {
    const snapshot = ["q-b", "q-e", "q-a", "q-c", "q-f"];
    expect(advanceTarget(snapshot, "q-e", new Set(["q-b", "q-a", "q-f"]))).toBe("q-a");
    // q-a and q-f were decided elsewhere meanwhile: skip them (q-c is not live).
    expect(advanceTarget(snapshot, "q-e", ["q-b"])).toBe("q-b"); // wraps to the top
    expect(advanceTarget(snapshot, "q-f", ["q-b", "q-f"])).toBe("q-b"); // the current never qualifies
    expect(advanceTarget(snapshot, "q-f", ["q-f"])).toBeNull(); // all caught up
    expect(advanceTarget([], "q-x", [])).toBeNull();
    // A current outside the snapshot (resolved) starts from the top.
    expect(advanceTarget(snapshot, "q-zz", ["q-a", "q-f"])).toBe("q-a");
  });
});

// --- the page keys ----------------------------------------------------------------

describe("questionKey (the page's keyboard model)", () => {
  const base: QuestionKeyState = {
    options: [{ approved: false }, { approved: true }],
    multiple: false,
    actionable: true,
    pick: null,
    hasPrev: true,
    hasNext: false,
  };

  it("walks with j/k and the arrows, clamped", () => {
    expect(questionKey("k", base)).toEqual({ kind: "prev" });
    expect(questionKey("ArrowLeft", base)).toEqual({ kind: "prev" });
    expect(questionKey("j", base)).toEqual({ kind: "none" });
    expect(questionKey("ArrowRight", { ...base, hasNext: true })).toEqual({ kind: "next" });
  });

  it("digits pick (never an approved single-choice option); Enter approves the pick", () => {
    expect(questionKey("1", base)).toEqual({ kind: "pick", index: 0 });
    expect(questionKey("2", base)).toEqual({ kind: "none" }); // approved: its button is Undo
    expect(questionKey("3", base)).toEqual({ kind: "none" }); // out of range
    expect(questionKey("Enter", base)).toEqual({ kind: "none" }); // no pick
    expect(questionKey("Enter", { ...base, pick: 0 })).toEqual({ kind: "approve", index: 0 });
    expect(questionKey("1", { ...base, actionable: false })).toEqual({ kind: "none" }); // resolved
  });

  it("multiple choice: an approved option is pickable and Enter removes it", () => {
    const multiple = { ...base, multiple: true };
    expect(questionKey("2", multiple)).toEqual({ kind: "pick", index: 1 });
    expect(questionKey("Enter", { ...multiple, pick: 1 })).toEqual({ kind: "unapprove", index: 1 });
  });

  it("o opens the ticket; Esc drops the pick, then goes back", () => {
    expect(questionKey("o", base)).toEqual({ kind: "open" });
    expect(questionKey("Escape", { ...base, pick: 0 })).toEqual({ kind: "unpick" });
    expect(questionKey("Escape", base)).toEqual({ kind: "back" });
  });
});

describe("contextExcerpt + questionPageLink", () => {
  it("takes the first prose paragraph, skipping headings, fences, tables and images", () => {
    expect(contextExcerpt(null)).toBeNull();
    expect(contextExcerpt("## Why\n\n```\ncode\n```\n\n| a |\n|---|\n\n![x](assets/x.png)\n\nThe  real\nreason.\n\nMore.")).toBe(
      "The real reason.",
    );
    expect(contextExcerpt("- one\n- two\n  wrapped")).toBe("one · two wrapped");
    expect(contextExcerpt("# Only a heading")).toBeNull();
  });

  it("links the page by qid alone", () => {
    expect(questionPageLink("TCK", "q-k3v9")).toBe("/TCK/q/q-k3v9");
  });
});

// --- QuestionDecision ----------------------------------------------------------------

describe("QuestionDecision", () => {
  let cleanup: (() => void) | null = null;
  afterEach(() => {
    cleanup?.();
    cleanup = null;
    for (const key of Object.keys(questionDrafts)) delete questionDrafts[key];
  });

  function mount(view: QuestionView, actions?: Partial<QuestionActions>): HTMLElement {
    const full: QuestionActions | undefined = actions
      ? { approve: async () => undefined, answer: async () => undefined, ...actions }
      : undefined;
    const harness = mountInto(QuestionDecision, { view, actions: full, headingLevel: 2 });
    cleanup = harness.destroy;
    flushSync();
    return harness.target;
  }

  it("renders the question, context, option bodies and badges; one Approve per option", async () => {
    const target = mount(
      q("q-1", {
        context: "Why it **matters**.",
        suggestions: [
          { text: "Refuse", approved: false, detail: "| a | b |\n|---|---|\n| 1 | 2 |", recommended: true },
          { text: "Allow", approved: false, detail: "- fast\n- risky", recommended: false },
        ],
        default: 1,
      }),
      {},
    );
    await settled(() => expect(target.querySelector('[data-testid="q-context"] strong')?.textContent).toBe("matters"));
    expect(target.querySelector('[data-testid="q-question"]')?.tagName).toBe("H2");
    const options = target.querySelectorAll('[data-testid="q-option"]');
    expect(options).toHaveLength(2);
    expect(options[0]!.querySelector("h3")?.textContent?.replace(/\s+/g, " ")).toContain("Option 1 · Refuse");
    expect(options[0]!.querySelector('[data-testid="q-badge-recommended"]')).not.toBeNull();
    expect(options[0]!.querySelector('[data-testid="q-badge-default"]')?.textContent).toBe("default if unanswered");
    expect(options[1]!.querySelector('[data-testid="q-badge-recommended"]')).toBeNull();
    // The option body renders as written: a table stays a table, a list a list.
    expect(options[0]!.querySelector('[data-testid="q-option-detail"] table')).not.toBeNull();
    expect(options[1]!.querySelectorAll('[data-testid="q-option-detail"] li')).toHaveLength(2);
    expect([...target.querySelectorAll('[data-testid="q-option-approve"]')].map((b) => b.textContent?.trim())).toEqual([
      "✓ Approve option 1",
      "✓ Approve option 2",
    ]);
    expect(target.querySelector('[data-testid="q-none"] h3')?.textContent).toBe("None of these, or not sure");
  });

  it("approves 1-based and shows a failure under the option that sent it", async () => {
    const approve = vi.fn(async (n: number) => {
      if (n === 2) throw new Error("already approved");
    });
    const target = mount(q("q-1"), { approve });
    (target.querySelector('[data-testid="q-option-approve"][data-idx="0"]') as HTMLButtonElement).click();
    await settled(() => expect(approve).toHaveBeenCalledWith(1));
    const second = target.querySelector('[data-testid="q-option-approve"][data-idx="1"]') as HTMLButtonElement;
    await settled(() => expect(second.disabled).toBe(false)); // the first write released the lock
    second.click();
    await settled(() =>
      expect(target.querySelector('[data-testid="q-option"][data-idx="1"] [data-testid="q-error"]')?.textContent).toBe(
        "already approved",
      ),
    );
    expect(target.querySelector('[data-testid="q-option"][data-idx="0"] [data-testid="q-error"]')).toBeNull();
  });

  it("Need more context needs both the action and the row's clarify key; the textarea is the note", async () => {
    const clarify = vi.fn(async () => undefined);
    const { clarify: _drop, ...noKey } = q("q-1");
    let target = mount(noKey as QuestionView, { clarify });
    expect(target.querySelector('[data-testid="q-clarify"]')).toBeNull(); // an older server: no key
    cleanup?.();
    target = mount(q("q-1"), {});
    expect(target.querySelector('[data-testid="q-clarify"]')).toBeNull(); // no action
    cleanup?.();
    target = mount(q("q-1"), { clarify });
    const area = target.querySelector('[data-testid="q-answer-text"]') as HTMLTextAreaElement;
    area.value = "Which beta?";
    area.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    (target.querySelector('[data-testid="q-clarify"]') as HTMLButtonElement).click();
    await settled(() => expect(clarify).toHaveBeenCalledWith("Which beta?"));
    await settled(() => expect(questionDrafts["q-1"]).toBeUndefined()); // the note was sent
  });

  it("multiple choice: Approve adds, an approved option offers Remove, Done → next once one is approved", async () => {
    const approve = vi.fn(async () => undefined);
    const unapprove = vi.fn(async () => undefined);
    const done = vi.fn();
    let target = mount(q("q-1", { multiple: true }), { approve, unapprove, done });
    expect(target.querySelector('[data-testid="q-multiple"]')?.textContent).toBe("Multiple choice — pick any");
    expect(target.querySelector('[data-testid="q-done"]')).toBeNull(); // nothing approved yet
    cleanup?.();
    target = mount(
      q("q-1", {
        status: "answered",
        multiple: true,
        suggestions: [
          { text: "eu", approved: true, detail: null, recommended: false },
          { text: "us", approved: false, detail: null, recommended: false },
        ],
      }),
      { approve, unapprove, done },
    );
    const undo = target.querySelector('[data-testid="q-option-undo"][data-idx="0"]') as HTMLButtonElement;
    expect(undo.textContent?.trim()).toBe("Remove");
    expect(target.querySelector('[data-testid="q-option"][data-idx="0"] [data-testid="q-option-approved"]')).not.toBeNull();
    undo.click();
    await settled(() => expect(unapprove).toHaveBeenCalledWith(1));
    const add = target.querySelector('[data-testid="q-option-approve"][data-idx="1"]') as HTMLButtonElement;
    await settled(() => expect(add.disabled).toBe(false));
    add.click();
    await settled(() => expect(approve).toHaveBeenCalledWith(2));
    const doneButton = target.querySelector('[data-testid="q-done"]') as HTMLButtonElement;
    await settled(() => expect(doneButton.disabled).toBe(false));
    doneButton.click();
    expect(done).toHaveBeenCalledTimes(1);
  });

  it("single choice keeps Approve on the other options of an answered question and offers Undo", () => {
    const target = mount(
      q("q-1", {
        status: "answered",
        suggestions: [
          { text: "a", approved: true, detail: null, recommended: false },
          { text: "b", approved: false, detail: null, recommended: false },
        ],
      }),
      { unapprove: async () => undefined },
    );
    expect(target.querySelector('[data-testid="q-option-undo"][data-idx="0"]')?.textContent?.trim()).toBe("Undo");
    expect(target.querySelector('[data-testid="q-option-approve"][data-idx="1"]')).not.toBeNull();
    expect(target.querySelector('[data-testid="q-done"]')).toBeNull();
  });

  it("read-only without actions: no buttons, no free-answer section", () => {
    const target = mount(q("q-1", { status: "resolved" }));
    expect(target.querySelectorAll("button")).toHaveLength(0);
    expect(target.querySelector('[data-testid="q-none"]')).toBeNull();
  });

  it("an empty answer never sends", async () => {
    const answer = vi.fn(async () => undefined);
    const target = mount(q("q-1"), { answer });
    (target.querySelector('[data-testid="q-answer-send"]') as HTMLButtonElement).click();
    flushSync();
    expect(target.querySelector('[data-testid="q-none"] [data-testid="q-error"]')?.textContent).toContain("empty answer text");
    expect(answer).not.toHaveBeenCalled();
  });
});

// --- the page, in the App shell -----------------------------------------------------

describe("the question page (/:code/q/:qid)", () => {
  let api: FakeApi;
  let rows: QuestionInboxRow[];
  let resolved: QuestionInboxRow[];
  let failApprove: string | null;
  let cleanup: (() => void) | null = null;

  function route(url: URL, init?: RequestInit): Response | null {
    const method = init?.method ?? "GET";
    const path = url.pathname;
    if (path === "/api/questions") {
      const wanted = url.searchParams.getAll("status");
      const list = wanted.includes("resolved") ? resolved : rows;
      return ok({ rows: list, total: list.length, shown: list.length });
    }
    const write = /^\/api\/tasks\/[^/]+\/questions\/([^/]+)\/(approve|answer|clarify)$/.exec(path);
    if (write && method === "POST") {
      const row = rows.find((candidate) => candidate.id === write[1]);
      if (!row) return envelopeError(404, "not_found", "no such question");
      if (write[2] === "approve") {
        if (failApprove) return envelopeError(422, "invalid", failApprove);
        const n = (JSON.parse(String(init?.body)) as { suggestion: number }).suggestion;
        row.suggestions = row.suggestions.map((s, index) => ({ ...s, approved: index === n - 1 || (row.multiple === true && s.approved) }));
        row.status = "answered";
      } else if (write[2] === "answer") {
        row.answer = { date: "2026-08-24T19:00:00Z", text: (JSON.parse(String(init?.body)) as { text: string }).text };
        row.status = "answered";
      } else {
        row.clarify = { note: null, date: "2026-08-24T19:00:00Z" };
      }
      return ok({ ...row });
    }
    return null;
  }

  beforeEach(() => {
    localStorage.clear();
    resetQueries();
    help.open = false;
    failApprove = null;
    rows = [
      q("q-one", { ticket_title: "First host" }),
      q("q-two", { blocking: true, ticket: "TCK-0002", ticket_title: "Blocking host", asked_by: "agent-7" }),
      q("q-three", { was: "q-000045" }),
      q("q-done", { status: "answered" }),
    ];
    resolved = [q("q-old", { status: "resolved", answer: { date: "2026-08-24T19:00:00Z", text: "settled" } })];
    api = fakeApi({}, route);
    Element.prototype.scrollIntoView = () => {};
  });

  afterEach(() => {
    cleanup?.();
    cleanup = null;
    vi.unstubAllGlobals();
  });

  async function open(path: string): Promise<HTMLElement> {
    navigate(path);
    const harness = mountInto(App, {});
    cleanup = harness.destroy;
    return harness.target;
  }

  const doc = (): Element | null => document.querySelector('[data-testid="qp-doc"]');
  const position = (): string =>
    document.querySelector('[data-testid="qp-walk-top"] [data-testid="qp-position"]')?.textContent?.replace(/\s+/g, " ").trim() ?? "";
  const press = (key: string): KeyboardEvent => {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
    document.body.dispatchEvent(event);
    flushSync();
    return event;
  };

  it("deep-links: the header shows the ticket, blocking, asker and N of M in the inbox's order", async () => {
    await open("/TCK/q/q-two");
    await settled(() => expect(doc()).not.toBeNull());
    expect(position()).toBe("1 of 3 open"); // blocking first
    const meta = document.querySelector('[data-testid="qp-meta"]')!;
    expect(meta.textContent).toContain("TCK-0002");
    expect(meta.textContent).toContain("Blocking host");
    expect(meta.querySelector('[data-testid="qp-blocking"]')).not.toBeNull();
    expect(meta.querySelector('[data-testid="qp-asker"]')?.textContent).toBe("asked by agent-7");
    expect(document.querySelector('[data-testid="q-question"]')?.tagName).toBe("H1");
    expect(document.querySelector('[data-testid="nav-questions"]')?.getAttribute("aria-current")).toBe("page");
  });

  it("j/k walk the same order with replace, and an answered question shows its state", async () => {
    await open("/TCK/q/q-two");
    await settled(() => expect(doc()).not.toBeNull());
    const depth = history.length;
    press("j");
    expect(location.pathname).toBe("/TCK/q/q-one");
    await settled(() => expect(position()).toBe("2 of 3 open"));
    press("ArrowRight");
    await settled(() => expect(position()).toBe("3 of 3 open"));
    press("j"); // clamped
    expect(location.pathname).toBe("/TCK/q/q-three");
    expect(history.length).toBe(depth); // replace, never push
    navigate("/TCK/q/q-done");
    await settled(() => expect(position()).toBe("answered · 3 open"));
  });

  it("TCK-y72z: an answered question's meta shows answered <age> from decided, and the outcome block", async () => {
    const decided = new Date(Date.now() - 3 * 3_600_000).toISOString();
    const done = rows.find((row) => row.id === "q-done")!;
    done.suggestions = [
      { text: "first", approved: false },
      { text: "second", approved: true },
    ];
    done.decided = decided;
    await open("/TCK/q/q-done");
    await settled(() => expect(doc()).not.toBeNull());
    const stamp = document.querySelector('[data-testid="qp-meta"] [data-testid="qp-decided"]') as HTMLElement;
    expect(stamp.textContent).toBe("answered 3h ago");
    expect(stamp.getAttribute("title")).toBe(absoluteStamp(decided));
    const outcome = document.querySelector('[data-testid="qp-doc"] [data-testid="q-outcome"]') as HTMLElement;
    expect(outcome.getAttribute("data-kind")).toBe("options");
    expect(outcome.querySelector('[data-testid="q-outcome-date"]')?.textContent).toBe("3h ago");
    // An open question has neither.
    navigate("/TCK/q/q-one");
    await settled(() => expect(position()).toBe("2 of 3 open"));
    expect(document.querySelector('[data-testid="qp-decided"]')).toBeNull();
    expect(document.querySelector('[data-testid="q-outcome"]')).toBeNull();
  });

  it("approve advances to the next waiting question at once; the last decision shows All caught up", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    (document.querySelector('[data-testid="q-option-approve"][data-idx="1"]') as HTMLButtonElement).click();
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-three"));
    const post = api.calls.find((call) => call.method === "POST")!;
    expect(post.path).toBe("/api/tasks/TCK-0001/questions/q-one/approve");
    expect(JSON.parse(String(post.body))).toEqual({ suggestion: 2 });
    // Answer q-three, then clarify q-two: nothing left → All caught up.
    await settled(() => expect(doc()?.closest("[data-qid]")?.getAttribute("data-qid")).toBe("q-three"));
    const area = document.querySelector('[data-testid="q-answer-text"]') as HTMLTextAreaElement;
    area.value = "my own words";
    area.dispatchEvent(new Event("input", { bubbles: true }));
    (document.querySelector('[data-testid="q-answer-send"]') as HTMLButtonElement).click();
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-two")); // wrapped to the top
    await settled(() => expect(document.querySelector('[data-testid="q-clarify"]')).not.toBeNull());
    (document.querySelector('[data-testid="q-clarify"]') as HTMLButtonElement).click();
    await settled(() => expect(document.querySelector('[data-testid="qp-caught-up"]')).not.toBeNull());
    expect(location.pathname).toBe("/TCK/q/q-two");
    expect(document.querySelector('[data-testid="qp-caught-up"]')?.textContent).toContain("more context");
  });

  it("a failed approve never moves; the error shows under its option", async () => {
    failApprove = "suggestion 1 is already approved";
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    (document.querySelector('[data-testid="q-option-approve"][data-idx="0"]') as HTMLButtonElement).click();
    await settled(() =>
      expect(document.querySelector('[data-testid="q-option"][data-idx="0"] [data-testid="q-error"]')?.textContent).toContain(
        "already approved",
      ),
    );
    expect(location.pathname).toBe("/TCK/q/q-one");
  });

  it("a legacy id redirects to the live one; resolved is read-only; unknown says so", async () => {
    await open("/TCK/q/q-000045");
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-three"));
    cleanup?.();
    resetQueries();
    await open("/TCK/q/q-old");
    await settled(() => expect(document.querySelector('[data-testid="qp-resolved"]')).not.toBeNull());
    expect(document.querySelectorAll('[data-testid="q-option-approve"]')).toHaveLength(0);
    expect(document.querySelector('[data-testid="q-none"]')).toBeNull();
    expect(position()).toBe("resolved · 3 open");
    cleanup?.();
    resetQueries();
    await open("/TCK/q/q-nope");
    await settled(() =>
      expect(document.querySelector('[data-testid="qp-notfound"]')?.textContent).toContain("No question q-nope in TCK"),
    );
  });

  it("live updates never move the reader: a banner names an answer from elsewhere; new questions change M", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(position()).toBe("2 of 3 open"));
    rows.push(q("q-new"));
    rows[0]!.status = "answered";
    rows[0]!.answer = { date: "2026-08-24T19:00:00Z", text: "from the CLI" };
    invalidate("/api/questions");
    await settled(() => expect(document.querySelector('[data-testid="qp-banner"]')?.textContent).toContain("Answered in another session"));
    expect(location.pathname).toBe("/TCK/q/q-one");
    expect(position()).toBe("answered · 3 open");
    (document.querySelector('[data-testid="qp-banner-next"]') as HTMLButtonElement).click();
    expect(location.pathname).toBe("/TCK/q/q-three");
  });

  it("an agent edit updates in place with a banner, and drops a pick whose options changed", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    press("2");
    expect(document.querySelector('[data-testid="q-option"][data-picked="true"]')).not.toBeNull();
    rows[0]!.question = "reworded?";
    rows[0]!.suggestions = [{ text: "only one", approved: false, detail: null, recommended: false }];
    rows[0]!.edited = "2026-08-24T19:00:00Z";
    rows[0]!.edited_by = "agent-7";
    invalidate("/api/questions");
    await settled(() => expect(document.querySelector('[data-testid="qp-banner"]')?.textContent).toContain("Edited by agent-7 just now"));
    expect(document.querySelector('[data-testid="q-question"]')?.textContent).toContain("reworded?");
    expect(document.querySelector('[data-testid="q-option"][data-picked="true"]')).toBeNull();
  });

  it("Esc closing the phone menu is consumed — the page stays", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    (document.querySelector('[data-testid="nav-menu"]') as HTMLButtonElement).click();
    flushSync();
    expect(document.querySelector('[data-testid="shell-menu"]')?.classList.contains("open")).toBe(true);
    expect(press("Escape").defaultPrevented).toBe(true);
    expect(document.querySelector('[data-testid="shell-menu"]')?.classList.contains("open")).toBe(false);
    expect(location.pathname).toBe("/TCK/q/q-one");
    press("Escape");
    expect(location.pathname).toBe("/TCK/q");
  });
});
