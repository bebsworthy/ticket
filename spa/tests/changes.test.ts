// The "Since your last visit" panel (TCK-sscm): which changes are lines, the
// button's count, and that only "Mark as seen" moves the mark — for the list
// on screen.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import TicketViews from "../src/routes/TicketViews.svelte";
import type { ChangesData } from "../src/api/types.ts";
import { ProjectFeed } from "../src/events/feed.svelte.ts";
import { GROUP_CAP, shownChanges, statusPath } from "../src/lib/changes.ts";
import { changesPanel } from "../src/lib/changesPanel.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, settled, type FakeOverride } from "./helpers.ts";

const AT = "2026-11-24T09:00:00Z";

function data(extra: Partial<ChangesData> = {}): ChangesData {
  return {
    since: { at: AT },
    token: "t1",
    actor: "Ada",
    total: 1,
    created: [],
    closed: [],
    moved: [],
    retitled: [],
    deleted: [],
    restored: [],
    questions: [],
    answered: [],
    comments: [],
    ...extra,
  };
}

const step = (status: string, by?: string, reasons?: string[]) => ({ status, at: AT, by, reasons });
const moved = (id: string, steps: ReturnType<typeof step>[], from?: string) => ({
  id,
  title: `Title ${id}`,
  from,
  to: steps.at(-1)!.status,
  at: AT,
  by: steps.at(-1)!.by,
  steps,
});
const created = (id: string, by?: string) => ({ id, title: `Title ${id}`, status: "todo", at: AT, by });

describe("the lines", () => {
  it("a status change shows its way and its reasons", () => {
    const row = moved("TCK-1", [step("doing", "bob", ["starting"]), step("done", "bob", ["shipped"])], "todo");
    expect(statusPath(row)).toBe("todo → doing → done");
    // Merged in from before the current status; unknown where it came from.
    expect(statusPath({ ...row, from: undefined, to: "todo" })).toBe("doing → done → todo");
    const { groups } = shownChanges(data({ closed: [row] }), "TCK");
    expect(groups.map((group) => group.heading)).toEqual(["Closed"]);
    expect(groups[0]!.lines[0]).toMatchObject({
      note: "todo → doing → done",
      detail: ["starting", "shipped"],
      href: "/TCK/t/TCK-1",
      by: "bob",
    });
  });

  it("leaves out and counts what the reader did, not what nobody signed", () => {
    const shown = shownChanges(
      data({
        created: [created("TCK-1", "Ada"), created("TCK-2", "agent:claude for Ada"), created("TCK-3")],
        // Part of the way is another's.
        moved: [moved("TCK-4", [step("todo", "bob"), step("doing", "Ada")]), moved("TCK-5", [step("doing", "Ada")])],
      }),
      "TCK",
    );
    expect(shown.groups.map((group) => group.lines.map((line) => line.ticket))).toEqual([
      ["TCK-2", "TCK-3"],
      ["TCK-4"],
    ]);
    expect([shown.count, shown.own]).toEqual([3, 2]);
    // Who the reader is, is unknown: nothing is the reader's.
    expect(shownChanges(data({ actor: undefined, created: [created("TCK-1", "Ada"), created("TCK-2")] }), "TCK").own).toBe(0);
  });

  it("questions, answers, comments and deletions", () => {
    const question = { id: "q-1", ticket: "TCK-1", title: "T", question: "Which?", status: "open", at: AT };
    const { groups } = shownChanges(
      data({
        deleted: [
          { id: "TCK-8", title: "Gone", at: AT, purged: false },
          { id: "TCK-9", purged: true },
        ],
        questions: [question],
        answered: [{ ...question, status: "answered", approved: ["This"], answer: "And that." }],
        comments: [{ id: "c-1", ticket: "TCK-1", title: "T", text: "Hm.", at: AT }],
      }),
      "TCK",
    );
    const line = (group: number, index = 0) => groups[group]!.lines[index]!;
    expect([line(0).href, line(0, 1).href, line(0, 1).note]).toEqual(["/TCK/t/TCK-8", null, "purged"]);
    expect(line(1)).toMatchObject({ text: "Which?", href: "/TCK/q/q-1", detail: ["T"] });
    expect(line(2).detail).toEqual(["answer: This", "answer: And that.", "T"]);
    expect(line(3)).toMatchObject({ text: "Hm.", href: "/TCK/t/TCK-1?tab=comments&focus=c-1" });
  });
});

describe("the panel", () => {
  let cleanup: (() => void) | null = null;
  let current: ChangesData;
  let posts: unknown[];

  beforeEach(() => {
    resetQueries();
    changesPanel.set("TCK", false);
    navigate("/TCK/board");
    posts = [];
  });
  afterEach(() => {
    cleanup?.();
    cleanup = null;
    vi.unstubAllGlobals();
  });

  function mount(onseen: () => Response): HTMLElement {
    const override: FakeOverride = (url, init) => {
      if (url.pathname === "/api/changes") return ok(current);
      if (url.pathname !== "/api/changes/seen") return null;
      posts.push(JSON.parse(String(init?.body)));
      return onseen();
    };
    fakeApi({}, override);
    const harness = mountInto(TicketViews, { code: "TCK", view: "board", feed: new ProjectFeed() });
    cleanup = harness.destroy;
    return harness.target;
  }
  const find = <E extends HTMLElement>(target: HTMLElement, id: string) =>
    target.querySelector<E>(`[data-testid="${id}"]`);

  async function open(target: HTMLElement): Promise<void> {
    await settled(() => expect(find(target, "changes-toggle")).not.toBeNull());
    find(target, "changes-toggle")!.click();
    flushSync();
  }

  it("opens on demand; marking sends the token of the list and closes it", async () => {
    current = data({ created: [created("TCK-1", "bob"), created("TCK-2", "Ada")] });
    const target = mount(() => {
      current = data({ total: 0, token: "t2" });
      return ok({ marked: AT });
    });
    await settled(() => expect(find(target, "changes-count")?.textContent).toBe("1"));
    expect(find(target, "changes-panel")).toBeNull();
    const toggle = find(target, "changes-toggle")!;
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    await open(target);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(find(target, "changes-panel")!.id).toBe(toggle.getAttribute("aria-controls"));
    expect(find(target, "changes-own")?.textContent).toContain("1 change of your own");
    expect(posts).toEqual([]);
    find(target, "changes-seen")!.click();
    await settled(() => {
      expect(find(target, "changes-panel")).toBeNull();
      expect(find(target, "changes-count")).toBeNull();
    });
    expect(posts).toEqual([{ token: "t1" }]);
    expect(document.activeElement).toBe(toggle);
    await open(target);
    expect(find(target, "changes-none")?.textContent).toContain("Nothing has changed.");
    expect(find(target, "changes-seen")).toBeNull();
  });

  it("a refused mark shows the new list and says so", async () => {
    current = data({ created: [created("TCK-1", "bob")] });
    const target = mount(() => {
      current = data({ created: [created("TCK-2", "bob"), created("TCK-1", "bob")], token: "t2" });
      return envelopeError(409, "conflict", "something changed");
    });
    await open(target);
    find(target, "changes-seen")!.click();
    await settled(() => {
      expect(target.querySelectorAll('[data-testid="changes-row"]')).toHaveLength(2);
      expect(find(target, "changes-problem")?.textContent).toContain("Something changed");
    });
  });

  it("caps a long group", async () => {
    current = data({ created: Array.from({ length: GROUP_CAP + 3 }, (_, n) => created(`TCK-${n}`)) });
    const target = mount(() => ok({}));
    await open(target);
    expect(target.querySelectorAll('[data-testid="changes-row"]')).toHaveLength(GROUP_CAP);
    expect(find(target, "changes-group")!.textContent).toContain("and 3 more");
    expect(find(target, "changes-count")!.textContent).toBe(String(GROUP_CAP + 3));
  });

  it("a server without the route shows no button", async () => {
    fakeApi({}, (url) => (url.pathname === "/api/changes" ? envelopeError(404, "not-found", "no") : null));
    const harness = mountInto(TicketViews, { code: "TCK", view: "board", feed: new ProjectFeed() });
    cleanup = harness.destroy;
    await settled(() => expect(find(harness.target, "filter-text")).not.toBeNull());
    expect(find(harness.target, "changes-toggle")).toBeNull();
  });
});
