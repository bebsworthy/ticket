// TCK-7v8m — the question page and its pieces: the pure walk/advance
// model (lib/questionWalk.ts), the inbox card's context excerpt, and the
// /:code/q/:qid page mounted in the App shell over a fake API (deep link,
// N of M, Decide and advance, undo, All caught up, failures, legacy ids,
// unknown/resolved qids, live updates, the menu-Esc handover). TCK-paa6:
// the decision panel itself is tests/decisionPanel.test.ts. The browser
// half (a real CLI and SSE) lives in e2e/question-page.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import {
  advanceTarget,
  inboxOrder,
  onClosedTicket,
  toDecide,
  triageGroups,
  triageOrder,
  waitingOnAgent,
  walk,
  walkPosition,
} from "../src/lib/questionWalk.ts";
import { absoluteStamp, contextExcerpt, questionPageLink } from "../src/lib/questions.ts";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";
import { help } from "../src/lib/help.svelte.ts";
import { undo } from "../src/lib/undo.svelte.ts";
import type { QuestionInboxRow } from "../src/api/types.ts";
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

describe("the triage model (TCK-t8a2)", () => {
  const flagged = { note: null, date: "2026-08-24T19:00:00Z" };

  it("To decide is open and unflagged; Waiting on agent is answered or flagged; the closed chip is done/canceled", () => {
    expect(toDecide(q("q-a"))).toBe(true);
    expect(toDecide(q("q-a", { clarify: flagged }))).toBe(false);
    expect(toDecide(q("q-a", { status: "answered" }))).toBe(false);
    expect(waitingOnAgent(q("q-a", { status: "answered" }))).toBe(true);
    expect(waitingOnAgent(q("q-a", { clarify: flagged }))).toBe(true);
    expect(waitingOnAgent(q("q-a"))).toBe(false);
    expect(waitingOnAgent(q("q-a", { status: "resolved" }))).toBe(false);
    expect(onClosedTicket({ ticket_status: "done" })).toBe(true);
    expect(onClosedTicket({ ticket_status: "canceled" })).toBe(true);
    expect(onClosedTicket({ ticket_status: "doing" })).toBe(false);
    expect(onClosedTicket({})).toBe(false);
  });

  it("groups by ticket in inbox order; a group holding a blocking question leads", () => {
    const rows = [
      q("q-1", { ticket: "T-A" }),
      q("q-2", { ticket: "T-B" }),
      q("q-3", { ticket: "T-A" }),
      q("q-4", { ticket: "T-C", blocking: true }),
      q("q-5", { ticket: "T-B", blocking: true }),
      q("q-6", { ticket: "T-C" }),
    ];
    expect(triageGroups(rows).map((group) => [group.ticket, group.rows.map((row) => row.id)])).toEqual([
      ["T-C", ["q-4", "q-6"]],
      ["T-B", ["q-5", "q-2"]],
      ["T-A", ["q-1", "q-3"]],
    ]);
    expect(triageOrder(rows).map((row) => row.id)).toEqual(["q-4", "q-6", "q-5", "q-2", "q-1", "q-3"]);
    // The walk and N of M follow the triage order, not the flat inbox order.
    expect(walk(rows).map((row) => row.id)).toEqual(["q-4", "q-6", "q-5", "q-2", "q-1", "q-3"]);
    expect(walkPosition(rows, "q-6")).toEqual({ n: 2, m: 6, state: "walk", prev: "q-4", next: "q-5" });
    expect(walkPosition(rows, "q-1")).toMatchObject({ n: 5, prev: "q-2", next: "q-3" });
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
    const unapprove = /^\/api\/tasks\/[^/]+\/questions\/([^/]+)\/approve$/.exec(path);
    if (unapprove && method === "DELETE") {
      const row = rows.find((candidate) => candidate.id === unapprove[1])!;
      row.suggestions = row.suggestions.map((s) => ({ ...s, approved: false }));
      row.status = row.answer ? "answered" : "open";
      return ok({ ...row });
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
    undo.dismiss();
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
    document.querySelector('[data-testid="q-nav-pos"]')?.textContent?.replace(/\s+/g, " ").trim() ?? "";
  const click = (selector: string): void => {
    (document.querySelector(selector) as HTMLElement).click();
    flushSync();
  };
  const typeInto = async (text: string): Promise<void> => {
    await settled(() => expect(document.querySelector('[data-testid="q-box-text"]')).not.toBeNull());
    const area = document.querySelector('[data-testid="q-box-text"]') as HTMLTextAreaElement;
    area.value = text;
    area.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
  };
  const press = (key: string): KeyboardEvent => {
    const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
    document.body.dispatchEvent(event);
    flushSync();
    return event;
  };

  it("deep-links: the panel shows the ticket, blocking, asker and N of M in the inbox's order", async () => {
    await open("/TCK/q/q-two");
    await settled(() => expect(doc()).not.toBeNull());
    expect(position()).toBe("1 of 3"); // blocking first
    const line = document.querySelector('[data-testid="q-ticket-line"]')!;
    expect(line.textContent).toContain("TCK-0002");
    expect(line.textContent).toContain("Blocking host");
    expect(document.querySelector('[data-testid="q-blocking"]')).not.toBeNull();
    expect(document.querySelector('[data-testid="q-asked"]')?.textContent).toContain("asked by agent-7");
    expect(document.querySelector('[data-testid="q-question"]')?.tagName).toBe("H1");
    expect(document.querySelector('[data-testid="nav-questions"]')?.getAttribute("aria-current")).toBe("page");
  });

  it("j/k walk the same order with replace, and an answered question shows its state", async () => {
    await open("/TCK/q/q-two");
    await settled(() => expect(doc()).not.toBeNull());
    const depth = history.length;
    press("j");
    expect(location.pathname).toBe("/TCK/q/q-one");
    await settled(() => expect(position()).toBe("2 of 3"));
    press("ArrowRight");
    await settled(() => expect(position()).toBe("3 of 3"));
    press("j"); // clamped
    expect(location.pathname).toBe("/TCK/q/q-three");
    expect(history.length).toBe(depth); // replace, never push
    navigate("/TCK/q/q-done");
    await settled(() => expect(position()).toBe("answered · 3 to decide"));
  });

  it("TCK-y72z: an answered question's decided strip is dated from decided", async () => {
    const decided = new Date(Date.now() - 3 * 3_600_000).toISOString();
    const done = rows.find((row) => row.id === "q-done")!;
    done.suggestions = [
      { text: "first", approved: false },
      { text: "second", approved: true },
    ];
    done.decided = decided;
    await open("/TCK/q/q-done");
    await settled(() => expect(doc()).not.toBeNull());
    const meta = document.querySelector('[data-testid="q-decided-meta"]') as HTMLElement;
    expect(meta.textContent).toContain("3h ago");
    expect(meta.querySelector("[title]")?.getAttribute("title")).toBe(absoluteStamp(decided));
    expect(document.querySelector('[data-testid="q-decided-choice"]')?.textContent).toBe("second");
    // An open question has no strip.
    navigate("/TCK/q/q-one");
    await settled(() => expect(position()).toBe("2 of 3"));
    expect(document.querySelector('[data-testid="q-status-decided"]')).toBeNull();
  });

  it("Decide advances to the next question to decide after the pause; the last decision shows Nothing to decide", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    click('[data-card="2"]');
    click('[data-testid="q-decide"]');
    // The decision lands and the toast shows before the move.
    await settled(() => expect(document.querySelector('[data-testid="undo-toast"]')).not.toBeNull());
    expect(location.pathname).toBe("/TCK/q/q-one");
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-three"));
    // The toast survives the per-qid remount.
    expect(document.querySelector('[data-testid="undo-message"]')?.textContent).toBe("Decided “second” on TCK-0001");
    const post = api.calls.find((call) => call.method === "POST")!;
    expect(post.path).toBe("/api/tasks/TCK-0001/questions/q-one/approve");
    expect(JSON.parse(String(post.body))).toEqual({ suggestion: 2 });
    // Answer q-three, then clarify q-two: nothing left → All caught up.
    await settled(() => expect(doc()?.closest("[data-qid]")?.getAttribute("data-qid")).toBe("q-three"));
    click('[data-testid="q-answer-open"]');
    await typeInto("my own words");
    click('[data-testid="q-box-send"]');
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-two")); // wrapped to the top
    await settled(() => expect(document.querySelector('[data-testid="q-clarify-open"]')).not.toBeNull());
    click('[data-testid="q-clarify-open"]');
    await typeInto("why?");
    click('[data-testid="q-box-send"]');
    await settled(() => expect(document.querySelector('[data-testid="qp-caught-up"]')).not.toBeNull());
    expect(location.pathname).toBe("/TCK/q/q-two");
    const caught = document.querySelector('[data-testid="qp-caught-up"]')!;
    expect(caught.textContent).toContain("Nothing to decide in TCK");
    expect(caught.textContent).toContain("more context");
    // q-done plus the three just decided wait on the agent.
    await settled(() => expect(document.querySelector('[data-testid="nothing-waiting"]')?.textContent).toBe("4 questions are waiting on the agent."));
    click('[data-testid="nothing-show-waiting"]');
    expect(location.pathname + location.search).toBe("/TCK/q?tab=waiting");
  });

  it("a failed Decide never moves; the error shows under the decide row", async () => {
    failApprove = "suggestion 1 is already approved";
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    click('[data-card="1"]');
    click('[data-testid="q-decide"]');
    await settled(() => expect(document.querySelector('[data-testid="q-error"]')?.textContent).toContain("already approved"));
    expect(location.pathname).toBe("/TCK/q/q-one");
    expect(document.querySelector('[data-testid="undo-toast"]')).toBeNull();
  });

  it("1 then Enter decides; the toast offers undo and u restores the question", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    press("1");
    expect(press("Enter").defaultPrevented).toBe(true);
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-three"));
    await settled(() => expect(document.querySelector('[data-testid="undo-message"]')?.textContent).toBe("Decided “first” on TCK-0001"));
    press("u");
    await settled(() => expect(api.calls.some((call) => call.method === "DELETE")).toBe(true));
    expect(api.calls.find((call) => call.method === "DELETE")!.path).toBe("/api/tasks/TCK-0001/questions/q-one/approve");
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-one"));
    await settled(() => expect(document.querySelector('[data-testid="undo-toast"]')).toBeNull());
  });

  it("TCK-czk2: an answer that alone mentions an asset fetches the ticket's list and embeds it", async () => {
    const asset = {
      id: "a-000007", ticket: "TCK-0001", filename: "data.json", mime: "application/json", kind: "json", size: 3,
      sha256: "0".repeat(64), caption: null, reference: "[data.json](assets/data.json)", version: 1, former_names: [],
      created_at: "2026-08-24T12:00:00Z", updated_at: "2026-08-24T12:00:00Z", deleted_at: null,
    };
    api = fakeApi({}, (url, init) => (url.pathname.endsWith("/assets") ? ok({ assets: [asset] }) : route(url, init)));
    const listed = (): number => api.calls.filter((call) => call.path === "/api/tasks/TCK-0001/assets").length;
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    expect(listed()).toBe(0); // nothing mentions one
    click('[data-testid="q-answer-open"]');
    await typeInto("Like this:\n\n[the data](assets/data.json)");
    click('[data-testid="q-box-send"]');
    await settled(() => {
      const note = document.querySelector('[data-testid="q-decided-note"]');
      expect(note?.querySelector('[data-testid="md-asset-card"]')?.getAttribute("data-asset")).toBe("data.json");
    });
    expect(listed()).toBeGreaterThan(0);
  });

  it("a legacy id redirects to the live one; resolved is read-only; unknown says so", async () => {
    await open("/TCK/q/q-000045");
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-three"));
    cleanup?.();
    resetQueries();
    await open("/TCK/q/q-old");
    await settled(() => expect(document.querySelector('[data-testid="qp-resolved"]')).not.toBeNull());
    expect(document.querySelector('[data-testid="q-decide-row"]')).toBeNull();
    expect(document.querySelector('[data-testid="q-status-decided"]')?.textContent).toContain("resolved");
    expect(position()).toBe("resolved · 3 to decide");
    cleanup?.();
    resetQueries();
    await open("/TCK/q/q-nope");
    await settled(() =>
      expect(document.querySelector('[data-testid="qp-notfound"]')?.textContent).toContain("No question q-nope in TCK"),
    );
  });

  it("live updates never move the reader: a banner names an answer from elsewhere; new questions change M", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(position()).toBe("2 of 3"));
    rows.push(q("q-new"));
    rows[0]!.status = "answered";
    rows[0]!.answer = { date: "2026-08-24T19:00:00Z", text: "from the CLI" };
    invalidate("/api/questions");
    await settled(() => expect(document.querySelector('[data-testid="qp-banner"]')?.textContent).toContain("Answered in another session"));
    expect(location.pathname).toBe("/TCK/q/q-one");
    expect(position()).toBe("answered · 3 to decide");
    (document.querySelector('[data-testid="qp-banner-next"]') as HTMLButtonElement).click();
    expect(location.pathname).toBe("/TCK/q/q-three");
  });

  it("an agent edit updates in place with a banner, and drops a choice whose options changed", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    press("2");
    expect(document.querySelector('[data-card="2"]')?.getAttribute("aria-checked")).toBe("true");
    rows[0]!.question = "reworded?";
    rows[0]!.suggestions = [{ text: "only one", approved: false, detail: null, recommended: false }];
    rows[0]!.edited = "2026-08-24T19:00:00Z";
    rows[0]!.edited_by = "agent-7";
    invalidate("/api/questions");
    await settled(() => expect(document.querySelector('[data-testid="qp-banner"]')?.textContent).toContain("Edited by agent-7 just now"));
    expect(document.querySelector('[data-testid="q-question"]')?.textContent).toContain("reworded?");
    expect(document.querySelector('[data-testid="q-option"][aria-checked="true"]')).toBeNull();
  });

  it("TCK-t8a2: on a phone the top row is qid · N of M · Ticket, and prev/next ride the sticky bar", async () => {
    vi.stubGlobal("matchMedia", (media: string) => ({
      matches: /48rem|coarse/.test(media),
      media,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    }));
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    const top = document.querySelector('[data-testid="q-top"]')!;
    expect(top.querySelector('[data-testid="q-nav-prev"]')).toBeNull();
    expect(position()).toBe("2 of 3");
    expect(top.querySelector('[data-testid="q-open-ticket"]')?.textContent?.trim()).toBe("Ticket");
    const bar = document.querySelector('[data-testid="q-stickybar"]')!;
    expect(bar.querySelector('[data-testid="q-decide-bar"]')?.textContent?.trim()).toBe("Choose an option");
    expect(document.querySelector('[data-testid="q-decide"]')).toBeNull();
    (bar.querySelector('[data-testid="q-nav-next"]') as HTMLButtonElement).click();
    flushSync();
    expect(location.pathname).toBe("/TCK/q/q-three");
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

  // --- the ticket drawer (TCK-srfk) ---

  it("o opens the ticket drawer (?peek=), opened from the question; the panel stays; Esc returns, then leaves", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    const before = history.length;
    press("o");
    expect(location.pathname + location.search).toBe("/TCK/q/q-one?peek=TCK-0001");
    expect(history.length).toBe(before + 1);
    const drawer = document.querySelector('[data-testid="peek"]')!;
    expect(drawer).not.toBeNull();
    expect(drawer.querySelector('[data-testid="peek-from"]')?.textContent?.replace(/\s+/g, " ").trim()).toBe(
      "Ticket · opened from q-one",
    );
    expect(doc()).not.toBeNull(); // the question stays under it
    // Esc 1: the drawer, focus back on the panel's Open ticket.
    expect(press("Escape").defaultPrevented).toBe(true);
    expect(document.querySelector('[data-testid="peek"]')).toBeNull();
    expect(document.activeElement?.getAttribute("data-testid")).toBe("q-open-ticket");
    expect(location.pathname).toBe("/TCK/q/q-one");
    // Esc 2: the page's own — back to the inbox.
    press("Escape");
    expect(location.pathname).toBe("/TCK/q");
  });

  it("Open ticket and a linkified id open the drawer; another id swaps it in place", async () => {
    rows[0]!.context = "Depends on TCK-0002 first.";
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    click('[data-testid="q-open-ticket"]');
    expect(new URLSearchParams(location.search).get("peek")).toBe("TCK-0001");
    const pushed = history.length;
    const link = [...document.querySelectorAll<HTMLAnchorElement>('[data-testid="q-context"] a')].find(
      (a) => a.textContent === "TCK-0002",
    );
    expect(link).toBeDefined();
    link!.click();
    flushSync();
    expect(new URLSearchParams(location.search).get("peek")).toBe("TCK-0002");
    expect(history.length).toBe(pushed); // a swap replaces
    expect(document.querySelector('[data-testid="peek-from"]')?.textContent).toContain("q-one");
    click('[data-testid="peek-close"]');
    expect(document.querySelector('[data-testid="peek"]')).toBeNull();
  });

  it("keys inside the drawer are the drawer's: no choice, no walk", async () => {
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    press("o");
    const inside = document.querySelector<HTMLElement>('[data-testid="peek-full"]')!;
    for (const key of ["1", "j"]) {
      const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
      inside.dispatchEvent(event);
      flushSync();
      expect(event.defaultPrevented).toBe(false);
    }
    expect(document.querySelector('[data-testid="q-option"][aria-checked="true"]')).toBeNull();
    expect(location.pathname).toBe("/TCK/q/q-one");
  });

  it("phone: the top row's Ticket opens the drawer; ✕ returns to the question", async () => {
    vi.stubGlobal("matchMedia", (media: string) => ({
      matches: /48rem|coarse/.test(media),
      media,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    }));
    await open("/TCK/q/q-one");
    await settled(() => expect(doc()).not.toBeNull());
    click('[data-testid="q-top"] [data-testid="q-open-ticket"]');
    expect(document.querySelector('[data-testid="peek"]')).not.toBeNull();
    click('[data-testid="peek-close"]');
    expect(document.querySelector('[data-testid="peek"]')).toBeNull();
    expect(doc()).not.toBeNull();
  });
});
