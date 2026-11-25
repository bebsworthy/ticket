// The activity page (TCK-9trw): entries as sentences, one write as one row,
// the reader's own days, the filters, the pages and the live refresh.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ActivityEntry } from "../src/api/types.ts";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import {
  activityDays,
  activitySearch,
  dayLabel,
  localTime,
  parseActivityFilters,
  type ActivityRow,
} from "../src/lib/activity.ts";
import { router } from "../src/lib/router.svelte.ts";
import Activity from "../src/routes/Activity.svelte";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, settled, sseStream, type FakeApi } from "./helpers.ts";

const AT = "2026-11-24T15:00:00Z";
const AGENT = "agent:claude for Ada";

function entry(extra: Partial<ActivityEntry>): ActivityEntry {
  return { at: AT, kind: "created", ticket: "TCK-1", title: "One", actor: "Ada", ...extra };
}
const rowsOf = (...entries: ActivityEntry[]): ActivityRow[] =>
  activityDays(entries, "TCK").flatMap((group) => group.rows);

/** Verb and rest around the ticket or document, then what is under it. */
function read(extra: Partial<ActivityEntry>): string {
  const row = rowsOf(entry(extra))[0]!;
  const about = row.ticket?.id ?? row.document?.text;
  const under = [...row.subject.map((link) => link.text), ...row.notes];
  return [`${row.verb} ${about} ${row.rest}`.trim(), ...under].join(" / ");
}

describe("the rows", () => {
  it("every kind is one sentence", () => {
    const question = { entity: "q-1", text: "Which?" };
    const comment = { entity: "c-1", text: "Hm." };
    expect(read({})).toBe("created TCK-1");
    expect(read({ kind: "moved", from: "todo", to: "doing", note: "because" })).toBe(
      "moved TCK-1 from todo to doing / because",
    );
    expect(read({ kind: "question", ...question })).toBe("asked on TCK-1 / Which?");
    expect(read({ kind: "answered", ...question, note: "This." })).toBe("answered a question on TCK-1 / Which? / This.");
    expect(read({ kind: "resolved", ...question })).toBe("resolved a question on TCK-1 / Which?");
    expect(read({ kind: "comment", ...comment })).toBe("commented on TCK-1 / Hm.");
    expect(read({ kind: "comment-closed", ...comment })).toBe("closed a comment on TCK-1 / Hm.");
    const asset = { kind: "asset", entity: "a-1", text: "a.png" } as const;
    expect(read({ ...asset, op: "asset.add" })).toBe("added an asset to TCK-1 / a.png");
    expect(read({ ...asset, op: "asset.replace" })).toBe("replaced an asset of TCK-1 / a.png");
    const doc = { kind: "doc-comment", ticket: undefined, title: undefined, entity: "docs/a b.md" } as const;
    expect(read({ ...doc, op: "comment.add", text: "Why?" })).toBe("commented on docs/a b.md / Why?");
    expect(read({ ...doc, op: "comment.close", text: "Why?", note: "So." })).toBe(
      "closed a comment on docs/a b.md / Why? / So.",
    );
  });

  it("leads to the ticket, the question, the comment, the document; not to what is gone", () => {
    const hrefs = (extra: Partial<ActivityEntry>) => {
      const row = rowsOf(entry(extra))[0]!;
      return [row.ticket?.href, row.document?.href, ...row.subject.map((link) => link.href)];
    };
    const page = "/TCK/t/TCK-1";
    expect(hrefs({})).toEqual([page, undefined]);
    expect(hrefs({ kind: "answered", entity: "q-1", text: "Which?" })).toEqual([page, undefined, "/TCK/q/q-1"]);
    expect(hrefs({ kind: "comment", entity: "c-1", text: "Hm." })).toEqual([
      page,
      undefined,
      `${page}?tab=comments&focus=c-1`,
    ]);
    const gone = rowsOf(entry({ kind: "comment", entity: "c-1", removed: true, deleted: true }))[0]!;
    expect(gone.subject).toEqual([{ text: "(removed)", href: null }]);
    expect(gone.ticket).toEqual({ id: "TCK-1", title: "One", href: page, deleted: true });
    expect(hrefs({ kind: "doc-comment", ticket: undefined, entity: "docs/a b.md", text: "Why?" })).toEqual([
      undefined,
      "/TCK/docs/docs/a%20b.md",
      null,
    ]);
  });

  it("one write is one row: assets together, one question's answers together, in their order", () => {
    const asset = (n: number, extra: Partial<ActivityEntry> = {}) =>
      entry({ kind: "asset", entity: `a-${n}`, text: `${n}.png`, op: "asset.add", ...extra });
    const rows = rowsOf(
      asset(3),
      asset(2, { removed: true }),
      asset(1),
      asset(0, { actor: "bob" }),
      asset(9, { actor: "bob", at: "2026-11-24T14:59:59Z" }),
    );
    expect(rows.map((row) => row.verb)).toEqual(["added 3 assets to", "added an asset to", "added an asset to"]);
    expect(rows[0]!.subject.map((link) => link.text)).toEqual(["1.png", "2.png (removed)", "3.png"]);

    const answered = (qid: string, note: string) => entry({ kind: "answered", entity: qid, text: "Which?", note });
    const answers = rowsOf(answered("q-2", "Two"), answered("q-1", "B"), answered("q-1", "A"));
    expect(answers.map((row) => row.notes)).toEqual([["Two"], ["A", "B"]]);
    expect(answers[1]!.subject).toHaveLength(1);

    // Two moves of one second are two moves, with keys of their own.
    const moves = rowsOf(entry({ kind: "moved", to: "doing" }), entry({ kind: "moved", to: "doing" }));
    expect(new Set(moves.map((row) => row.key)).size).toBe(2);
  });

  it("the days are the reader's, across the time zone", () => {
    // vitest pins TZ=America/New_York: UTC-5 in November.
    const at = (stamp: string) => entry({ at: stamp });
    const days = activityDays(
      [at("2026-11-25T05:00:00Z"), at("2026-11-25T04:59:59Z"), at("2026-11-24T06:00:00Z"), at("2026-11-24T01:00:00Z")],
      "TCK",
    );
    expect(days.map((group) => [group.day, group.rows.length])).toEqual([
      ["2026-11-25", 1],
      ["2026-11-24", 2],
      ["2026-11-23", 1],
    ]);
    expect(localTime("2026-11-25T04:59:59Z")).toBe("23:59");
    const now = Date.parse("2026-11-26T01:00:00Z"); // 20:00 on the 25th
    expect(days.map((group) => dayLabel(group.day, now))).toEqual(["Today", "Yesterday", "2026-11-23"]);
    // The day the clocks go back has 25 hours.
    expect(dayLabel("2026-11-01", Date.parse("2026-11-02T04:30:00Z"))).toBe("Today");
    expect(dayLabel("2026-10-31", Date.parse("2026-11-02T04:30:00Z"))).toBe("Yesterday");
  });

  it("the filters ride the query; an unknown kind is none", () => {
    expect(parseActivityFilters("?kind=moved&actor=agent%3A")).toEqual({ kind: "moved", actor: "agent:" });
    expect(parseActivityFilters("?kind=doing&actor=")).toEqual({ kind: null, actor: null });
    expect(activitySearch({ kind: "moved", actor: "agent:claude for Ada" })).toBe(
      "?kind=moved&actor=agent%3Aclaude+for+Ada",
    );
    expect(activitySearch({ kind: null, actor: null })).toBe("");
  });
});

describe("the page", () => {
  let cleanup: (() => void) | null = null;
  let current: ActivityEntry[];
  let api: FakeApi;

  beforeEach(() => {
    resetQueries();
    current = [];
  });
  afterEach(() => {
    cleanup?.();
    cleanup = null;
    vi.unstubAllGlobals();
  });

  /** The server: filters, and pages by index. */
  function mount(path = "/TCK/activity", notes?: string[]): HTMLElement {
    navigate(path);
    api = fakeApi({}, (url) => {
      if (url.pathname !== "/api/activity") return null;
      const asked = (name: string) => url.searchParams.get(name);
      if (asked("actor") === "bad") return envelopeError(422, "invalid", "no such actor");
      const rows = current.filter(
        (row) =>
          (asked("kind") === null || row.kind === asked("kind")) &&
          (asked("actor") === null ||
            (asked("actor") === "agent:" ? row.actor?.startsWith("agent:") : row.actor === asked("actor"))),
      );
      const from = Number(asked("cursor") ?? 0);
      const to = from + Number(asked("limit") ?? 100);
      return ok({ rows: rows.slice(from, to), next: to < rows.length ? String(to) : null, actor: "Ada", notes });
    });
    const harness = mountInto(Activity, { code: "TCK" });
    cleanup = harness.destroy;
    return harness.target;
  }
  const find = <E extends HTMLElement>(target: HTMLElement, id: string) =>
    target.querySelector<E>(`[data-testid="${id}"]`);
  const shown = (target: HTMLElement) =>
    [...target.querySelectorAll<HTMLElement>('[data-testid="activity-row"]')].map((row) =>
      row.querySelector(".what")!.textContent!.replace(/\s+/g, " ").trim(),
    );
  const asked = () => api.calls.filter((call) => call.path === "/api/activity").map((call) => call.search);

  function choose(target: HTMLElement, id: string, value: string): void {
    const select = find<HTMLSelectElement>(target, id)!;
    select.value = value;
    select.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
  }

  it("shows who did what; a plain click opens the ticket, with the page as its origin", async () => {
    current = [
      entry({ kind: "moved", from: "todo", to: "doing", note: "because", actor: AGENT }),
      entry({ deleted: true, actor: undefined }),
    ];
    const target = mount();
    await settled(() =>
      expect(shown(target)).toEqual([
        "agent · claude moved TCK-1 One from todo to doing because",
        "created TCK-1 One (deleted)",
      ]),
    );
    expect(find(target, "activity-row")!.querySelector(".actor")!.getAttribute("title")).toBe(
      "agent · claude, on behalf of Ada",
    );
    expect(find(target, "activity-row")!.querySelector("time")!.textContent).toBe("10:00");
    expect(find(target, "activity-more")).toBeNull();
    target.querySelector<HTMLElement>("a.ticket")!.click();
    expect(router.route).toEqual({ name: "detail", code: "TCK", id: "TCK-1" });
    expect(router.from).toEqual({ section: "activity", url: "/TCK/activity" });
  });

  it("filters by kind and by who, in the URL; nothing found offers Clear", async () => {
    current = [entry({ kind: "moved", to: "doing", actor: AGENT }), entry({}), entry({ actor: "bob" })];
    const target = mount();
    await settled(() => expect(shown(target)).toHaveLength(3));
    choose(target, "activity-actor", "agent:");
    await settled(() => expect(shown(target)).toHaveLength(1));
    expect(location.search).toBe("?actor=agent%3A");
    choose(target, "activity-kind", "created");
    await settled(() => expect(find(target, "activity-none")?.textContent).toContain("Nothing matches"));
    expect(location.search).toBe("?kind=created&actor=agent%3A");
    const me = [...find<HTMLSelectElement>(target, "activity-actor")!.options];
    expect(me.map((option) => option.textContent)).toEqual(["Everyone", "Only agents", "Only me"]);
    choose(target, "activity-actor", "Ada");
    await settled(() => expect(shown(target)).toEqual(["Ada created TCK-1 One"]));
    choose(target, "activity-kind", "asset");
    await settled(() => expect(find(target, "activity-clear")).not.toBeNull());
    find(target, "activity-clear")!.click();
    flushSync();
    await settled(() => expect(shown(target)).toHaveLength(3));
    expect(location.search).toBe("");
  });

  it("starts from the URL, whoever it names, and follows a history step", async () => {
    current = [entry({ kind: "moved", to: "doing", actor: "bob" }), entry({})];
    const target = mount("/TCK/activity?kind=moved&actor=bob");
    await settled(() => expect(shown(target)).toEqual(["bob moved TCK-1 One to doing"]));
    expect(find<HTMLSelectElement>(target, "activity-actor")!.value).toBe("bob");
    expect(find<HTMLSelectElement>(target, "activity-kind")!.value).toBe("moved");
    history.replaceState(null, "", "/TCK/activity?actor=Ada");
    window.dispatchEvent(new PopStateEvent("popstate"));
    flushSync();
    await settled(() => expect(shown(target)).toEqual(["Ada created TCK-1 One"]));
    expect(find<HTMLSelectElement>(target, "activity-actor")!.value).toBe("Ada");
  });

  it("Show more makes the list longer, and a live event keeps its length", async () => {
    current = Array.from({ length: 250 }, (_, n) => entry({ ticket: `TCK-${n}`, kind: "created" }));
    const target = mount("/TCK/activity?kind=created");
    await settled(() => expect(shown(target)).toHaveLength(100));
    find(target, "activity-more")!.click();
    await settled(() => expect(shown(target)).toHaveLength(200));
    find(target, "activity-more")!.click();
    await settled(() => expect(shown(target)).toHaveLength(250));
    expect(find(target, "activity-more")).toBeNull();
    expect(asked()).toEqual(["100", "200", "300"].map((limit) => `?kind=created&limit=${limit}`));

    current = [entry({ ticket: "TCK-new" }), ...current];
    const frame = (event: string, body: unknown) => `event: ${event}\ndata: ${JSON.stringify(body)}\n\n`;
    const feed = new ProjectFeed({
      fetchImpl: () =>
        Promise.resolve(
          sseStream([
            frame("hello", { type: "hello", fallback: { poll_ms: 10_000 } }),
            frame("task", { type: "task", kind: "created", id: "TCK-new" }),
          ]),
        ),
    });
    feed.start("TCK");
    await settled(() => expect(shown(target)).toHaveLength(251));
    expect(shown(target)[0]).toBe("Ada created TCK-new One");
    feed.stop();

    // Back from a ticket: the list is as long as it was.
    cleanup!();
    resetQueries();
    const again = mount("/TCK/activity?kind=created");
    await settled(() => expect(shown(again)).toHaveLength(251));
  });

  it("a long list comes in pages the server allows", async () => {
    current = Array.from({ length: 1300 }, (_, n) => entry({ ticket: `TCK-${n}`, kind: "asset", op: "asset.add" }));
    const target = mount("/TCK/activity?kind=asset");
    for (let length = 100; length < 600; length += 100) {
      await settled(() => expect(shown(target)).toHaveLength(length));
      find(target, "activity-more")!.click();
      flushSync();
    }
    await settled(() => expect(shown(target)).toHaveLength(600));
    expect(asked().slice(-2)).toEqual(["?kind=asset&limit=500", "?kind=asset&cursor=500&limit=100"]);
  });

  it("says what could not be read, and why there is nothing", async () => {
    const target = mount("/TCK/activity", ["comments on documents: line 1"]);
    await settled(() => expect(find(target, "activity-none")?.textContent).toContain("Nothing has happened yet."));
    expect(find(target, "activity-clear")).toBeNull();
    expect(find(target, "activity-note")!.textContent).toBe("Not shown: comments on documents: line 1");
    cleanup!();
    const broken = mount("/TCK/activity?actor=bad");
    await settled(() => expect(find(broken, "activity-error")?.textContent).toBe("no such actor"));
    expect(find(broken, "activity-none")).toBeNull();
  });
});
