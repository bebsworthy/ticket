// The `?` sheet ↔ handler table (TCK-4mks): every row of lib/shortcuts.ts
// has a driver here that performs the binding on the mounted App shell
// (fakeApi world: a board, a two-question inbox, a detail page) and
// asserts the row's CORE effect — the compound details (theme presets,
// range math, bulk stop rules) stay with board.test.ts / bulk.test.ts /
// questions.test.ts / detail.test.ts. The exhaustiveness check makes a
// new sheet row without a driver (or a stale driver) fail.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import ShortcutHelp from "../src/components/ShortcutHelp.svelte";
import { shortcuts, shortcutsIn } from "../src/lib/shortcuts.ts";
import { closePalette, palette } from "../src/lib/palette.svelte.ts";
import { help } from "../src/lib/help.svelte.ts";
import { undo } from "../src/lib/undo.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import type { QuestionInboxRow, Ticket } from "../src/api/types.ts";
import { captureDefault, fakeApi, mountInto, navigate, ok, settled, type FakeApi } from "./helpers.ts";

// --- the world ----------------------------------------------------------------------

function row(id: string, status: string, title: string): Ticket {
  return {
    id,
    num: Number(id.split("-")[1]),
    title,
    status,
    theme: null,
    release: null,
    card_rank: null,
    created_at: "2026-08-24T18:00:00Z",
    modified_at: "2026-08-24T18:00:00Z",
    closed_at: null,
    status_changed_at: "2026-08-24T18:00:00Z",
    desc_hash: "d",
    spec_hash: "s",
    revision: "r1",
    description: "# Desc\n",
    spec: "",
    deleted_at: null,
  };
}

// Two todo cards and one doing card: j/k walk the todo column, h/l step
// to doing and back.
const TASKS = [row("TCK-0001", "todo", "Foundation"), row("TCK-0002", "todo", "Village"), row("TCK-0003", "doing", "Serve loop")];

function question(id: string, ticket: string): QuestionInboxRow {
  return {
    id,
    date: "2026-08-24T18:00:00Z",
    status: "open",
    question: `question ${id}`,
    suggestions: [
      { text: "first", approved: false },
      { text: "second", approved: false },
    ],
    answer: null,
    ticket,
    ticket_title: `Host of ${ticket}`,
    ticket_deleted: false,
  };
}

const QUESTIONS = [question("q-000001", "TCK-0001"), question("q-000002", "TCK-0002")];

/** The routes beyond the shared fake: the inbox (+ approve), the detail
 * documents (+ the desc PUT), and the detail sidebar's chain / similar. */
function extraRoutes(url: URL): Response | null {
  const path = url.pathname;
  if (path === "/api/questions") return ok({ rows: QUESTIONS, total: QUESTIONS.length, shown: QUESTIONS.length });
  if (/\/questions\/q-\d+\/approve$/.test(path)) return ok({ ...QUESTIONS[0], status: "answered" });
  if (/\/questions\/q-\d+\/approve\/\d+$/.test(path)) return ok({ ...QUESTIONS[0] });
  if (path === "/api/docs") {
    const files = [{ path: "a.md", title: null, size: 4, stamp: "s", excluded: false }];
    return ok({ available: true, task_dir: "docs/tasks", files, comments: {} });
  }
  if (path === "/api/docs/file") {
    const file = { path: "a.md", title: null, kind: "markdown", mime: "text/markdown", size: 4, stamp: "s" };
    return ok({ ...file, hash: "h", content: "# A\n", comments: [] });
  }
  const doc = /^\/api\/tasks\/([^/]+)\/(desc|spec)$/.exec(path);
  if (doc) {
    return ok({
      target: doc[2],
      hash: doc[2] === "desc" ? "d" : "s",
      content: doc[2] === "desc" ? "# Desc\n" : "",
      // The PUT summary shape (ignored by a GET reader).
      op: "set",
      old_lines: 1,
      new_lines: 1,
      old_hash: "d",
      new_hash: "d2",
      old_revision: "r1",
      new_revision: "r2",
      reanchor: { considered: 0, reanchored: 0, fuzzy: 0, drifted: 0 },
    });
  }
  if (/^\/api\/tasks\/[^/]+\/chain$/.test(path)) return ok({ id: path.split("/")[3], chain: [] });
  if (/^\/api\/tasks\/[^/]+\/similar$/.test(path)) return ok({ engine: "fts", rows: [], shown: 0, total: 0 });
  return null;
}

let api: FakeApi;
let cleanup: (() => void) | null = null;

beforeEach(() => {
  localStorage.clear();
  resetQueries();
  navigate("/");
  help.open = false;
  api = fakeApi({ tasks: TASKS.map((ticket) => ({ ...ticket })) }, extraRoutes);
  // jsdom has no scrollIntoView; the cursor's scroll effect fires per move.
  Element.prototype.scrollIntoView = () => {};
});

afterEach(() => {
  cleanup?.();
  cleanup = null;
  undo.dismiss();
  closePalette();
  help.open = false;
  vi.unstubAllGlobals();
});

// --- harness ------------------------------------------------------------------------

async function openApp(path: string): Promise<HTMLElement> {
  navigate(path);
  const harness = mountInto(App, {});
  cleanup = harness.destroy;
  return harness.target;
}

function press(key: string, init: KeyboardEventInit = {}, on: EventTarget = document.body): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  on.dispatchEvent(event);
  flushSync();
  return event;
}

const card = (id: string): Element | null => document.querySelector(`[data-testid="ticket-card"][data-id="${id}"]`);
const cursor = (): string | null => document.querySelector(".card.selected")?.getAttribute("data-id") ?? null;
const picked = (): string[] =>
  [...document.querySelectorAll(".card.picked")].map((el) => el.getAttribute("data-id") ?? "");
const cardLink = (id: string): Element => card(id)!.querySelector('[data-testid="card-open"]')!;
const patchesOf = (): Array<{ id: string; body: Record<string, unknown> }> =>
  api.calls
    .filter((call) => call.method === "PATCH")
    .map((call) => ({ id: call.path.split("/")[3]!, body: JSON.parse(String(call.body)) as Record<string, unknown> }));

async function board(): Promise<void> {
  await openApp("/TCK");
  await settled(() => expect(card("TCK-0003")).not.toBeNull());
}

const selectedQuestion = (): string | null =>
  document.querySelector('[data-testid="inbox-row"][aria-current="true"]')?.getAttribute("data-qid") ?? null;
const chosen = (): string[] =>
  [...document.querySelectorAll('[data-testid="q-option"][aria-checked="true"]')].map((el) => el.getAttribute("data-card") ?? "");
const box = (): string | null => document.querySelector('[data-testid="q-box"]')?.getAttribute("data-box") ?? null;

/** The inbox with its first question selected: the one panel beside the
 * list shows it and owns the decision keys (TCK-t8a2). */
async function inbox(): Promise<void> {
  await openApp("/TCK/q");
  await settled(() => expect(selectedQuestion()).toBe("q-000001"));
  await settled(() => expect(document.querySelector('[data-testid="inbox-panel"] [data-card="2"]')).not.toBeNull());
}

async function questionPage(): Promise<void> {
  await openApp("/TCK/q/q-000001");
  await settled(() => expect(document.querySelector('[data-testid="q-option"][data-idx="1"]')).not.toBeNull());
}

async function detail(): Promise<void> {
  await openApp("/TCK/t/TCK-0001");
  await settled(() => expect(document.querySelector('[data-testid="editor-edit"]')).not.toBeNull());
}

async function docsPage(): Promise<void> {
  await openApp("/TCK/docs/a.md");
  await settled(() => expect(document.querySelector('[data-testid="editor-edit"]')).not.toBeNull());
}

// --- one driver per sheet row -------------------------------------------------------

const drivers: Record<string, () => Promise<void>> = {
  "board-cursor": async () => {
    await board();
    press("j");
    expect(cursor()).toBe("TCK-0001");
    press("j");
    expect(cursor()).toBe("TCK-0002");
    press("k");
    expect(cursor()).toBe("TCK-0001");
  },
  "board-column": async () => {
    await board();
    press("j");
    press("l");
    expect(cursor()).toBe("TCK-0003");
    press("h");
    expect(cursor()).toBe("TCK-0001");
  },
  "board-new": async () => {
    await board();
    press("j");
    press("l"); // the cursor rests in doing
    press("c");
    await settled(() =>
      expect(document.querySelector<HTMLSelectElement>('[data-testid="composer-status"]')?.value).toBe("doing"),
    );
  },
  "board-pick": async () => {
    await board();
    press("j");
    press("x");
    expect(picked()).toEqual(["TCK-0001"]);
    expect(cursor()).toBe("TCK-0002"); // an add advances the cursor
    press("k");
    press("x");
    expect(picked()).toEqual([]);
  },
  "board-extend": async () => {
    await board();
    press("j");
    press("J", { shiftKey: true });
    expect(cursor()).toBe("TCK-0002");
    expect(picked()).toEqual(["TCK-0001", "TCK-0002"]);
    press("K", { shiftKey: true });
    expect(cursor()).toBe("TCK-0001");
  },
  "board-alt-click": async () => {
    await board();
    expect(captureDefault(cardLink("TCK-0001"), { altKey: true })).toBe(true); // a selection, not a download
    expect(picked()).toEqual(["TCK-0001"]);
    expect(captureDefault(cardLink("TCK-0001"), { altKey: true })).toBe(true);
    expect(picked()).toEqual([]);
    captureDefault(cardLink("TCK-0001"), { altKey: true });
    expect(captureDefault(cardLink("TCK-0002"), { shiftKey: true })).toBe(true);
    expect(picked()).toEqual(["TCK-0001", "TCK-0002"]);
  },
  "board-mod-click": async () => {
    await board();
    for (const init of [{ metaKey: true }, { ctrlKey: true }, { button: 1 }]) {
      expect(captureDefault(cardLink("TCK-0001"), init), JSON.stringify(init)).toBe(false); // the browser's new tab
    }
    expect(picked()).toEqual([]);
    expect(location.pathname + location.search).toBe("/TCK/board");
  },
  "board-status": async () => {
    await board();
    press("j");
    press("4"); // the cursor ticket → doing
    await settled(() => expect(patchesOf()).toHaveLength(1));
    expect(patchesOf()[0]).toEqual({ id: "TCK-0001", body: { status: "doing", expect_revision: "r1" } });
    press("x"); // pick the new cursor card (the next todo)
    const pickedId = picked()[0]!;
    press("2"); // the bulk set → backlog
    await settled(() => expect(patchesOf()).toHaveLength(2));
    expect(patchesOf()[1]).toMatchObject({ id: pickedId, body: { status: "backlog" } });
  },
  "board-open": async () => {
    await board();
    press("j");
    press("Enter");
    expect(location.pathname).toBe("/TCK/t/TCK-0001");
  },
  "board-escape": async () => {
    await board();
    press("j");
    press("x");
    expect(picked()).toEqual(["TCK-0001"]);
    press("Escape");
    expect(picked()).toEqual([]);
    expect(cursor()).toBe("TCK-0002"); // the cursor survives the first esc
    press("Escape");
    expect(cursor()).toBeNull();
  },
  "board-find": async () => {
    await board();
    const event = press("/");
    expect(event.defaultPrevented).toBe(true);
    expect(document.activeElement?.getAttribute("data-testid")).toBe("filter-text");
  },

  "questions-move": async () => {
    await inbox();
    press("j");
    expect(selectedQuestion()).toBe("q-000002");
    expect(document.querySelector('[data-testid="decision-panel"]')?.getAttribute("data-qid")).toBe("q-000002");
    press("k");
    expect(selectedQuestion()).toBe("q-000001");
  },
  "questions-pick": async () => {
    await inbox();
    press("2");
    expect(chosen()).toEqual(["2"]);
    expect(api.calls.filter((call) => call.method === "POST")).toEqual([]); // nothing sent
  },
  "questions-enter": async () => {
    await inbox();
    press("1");
    expect(press("Enter").defaultPrevented).toBe(true);
    await settled(() => expect(api.calls.filter((call) => call.method === "POST")).toHaveLength(1));
    const post = api.calls.find((call) => call.method === "POST")!;
    expect(post.path).toBe("/api/tasks/TCK-0001/questions/q-000001/approve");
    expect(JSON.parse(String(post.body))).toEqual({ suggestion: 1 });
    // The panel then moves on to the next question to decide.
    await settled(() => expect(selectedQuestion()).toBe("q-000002"));
  },
  "questions-answer": async () => {
    await inbox();
    press("a");
    await settled(() => expect(box()).toBe("answer"));
    press("Escape");
    press("1");
    press("a");
    await settled(() => expect(box()).toBe("note"));
  },
  "questions-clarify": async () => {
    await inbox();
    press("c");
    await settled(() => expect(box()).toBe("clarify"));
  },
  "questions-open": async () => {
    await inbox();
    press("j");
    press("o");
    // TCK-srfk: the ticket opens in the drawer over the inbox.
    expect(location.pathname).toBe("/TCK/q");
    expect(new URLSearchParams(location.search).get("peek")).toBe("TCK-0002");
  },
  "questions-undo": async () => {
    await inbox();
    press("1");
    press("Enter");
    await settled(() => expect(document.querySelector('[data-testid="undo-toast"]')).not.toBeNull());
    expect(press("u").defaultPrevented).toBe(true);
    await settled(() => expect(api.calls.filter((call) => call.method === "DELETE")).toHaveLength(1));
    expect(api.calls.find((call) => call.method === "DELETE")!.path).toBe("/api/tasks/TCK-0001/questions/q-000001/approve");
    await settled(() => expect(selectedQuestion()).toBe("q-000001"));
  },

  "question-walk": async () => {
    await questionPage();
    for (const [key, path] of [
      ["j", "/TCK/q/q-000002"],
      ["k", "/TCK/q/q-000001"],
      ["ArrowRight", "/TCK/q/q-000002"],
      ["ArrowLeft", "/TCK/q/q-000001"],
    ] as const) {
      press(key);
      expect(location.pathname, key).toBe(path);
      await settled(() => expect(document.querySelector('[data-testid="q-option"]')).not.toBeNull());
    }
  },
  "question-pick": async () => {
    await questionPage();
    press("2");
    expect(chosen()).toEqual(["2"]);
    expect(api.calls.filter((call) => call.method === "POST")).toEqual([]); // nothing sent
  },
  "question-enter": async () => {
    await questionPage();
    press("1");
    press("Enter");
    await settled(() => expect(api.calls.filter((call) => call.method === "POST")).toHaveLength(1));
    const post = api.calls.find((call) => call.method === "POST")!;
    expect(post.path).toBe("/api/tasks/TCK-0001/questions/q-000001/approve");
    expect(JSON.parse(String(post.body))).toEqual({ suggestion: 1 });
    // A decision advances to the next question.
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-000002"));
  },
  "question-answer": async () => {
    await questionPage();
    press("a");
    await settled(() => expect(box()).toBe("answer"));
  },
  "question-clarify": async () => {
    await questionPage();
    press("c");
    await settled(() => expect(box()).toBe("clarify"));
  },
  "question-undo": async () => {
    await questionPage();
    press("1");
    press("Enter");
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-000002"));
    expect(press("u").defaultPrevented).toBe(true);
    await settled(() => expect(api.calls.filter((call) => call.method === "DELETE")).toHaveLength(1));
    await settled(() => expect(location.pathname).toBe("/TCK/q/q-000001"));
  },
  "question-open": async () => {
    await questionPage();
    press("o");
    // TCK-srfk: the ticket opens in the drawer over the page.
    expect(location.pathname).toBe("/TCK/q/q-000001");
    expect(new URLSearchParams(location.search).get("peek")).toBe("TCK-0001");
  },
  "question-escape": async () => {
    await questionPage();
    press("a");
    await settled(() => expect(box()).toBe("answer"));
    expect(press("Escape").defaultPrevented).toBe(true);
    expect(box()).toBeNull();
    expect(location.pathname).toBe("/TCK/q/q-000001");
    press("Escape");
    expect(location.pathname).toBe("/TCK/q");
  },

  "global-palette": async () => {
    await board();
    for (const init of [{ metaKey: true }, { ctrlKey: true }]) {
      press("k", init);
      expect(palette.open, JSON.stringify(init)).toBe(true);
      await settled(() => expect(document.querySelector('[data-testid="command-palette"]')).not.toBeNull());
      closePalette();
      flushSync();
    }
  },
  "global-help": async () => {
    await board();
    press("?");
    expect(help.open).toBe(true);
    await settled(() => expect(document.querySelector('[data-testid="shortcut-help"]')).not.toBeNull());
  },
  "global-sidebar": async () => {
    await board();
    const side = document.querySelector('[data-testid="sidebar"]')!;
    const before = side.classList.contains("folded");
    press("[");
    expect(side.classList.contains("folded")).toBe(!before);
  },
  "detail-edit": async () => {
    await detail();
    press("e");
    await settled(() =>
      expect(document.querySelector('[data-testid="editor-source"]')?.getAttribute("data-tab")).toBe("desc"),
    );
  },
  "detail-save": async () => {
    await detail();
    press("e");
    await settled(() => expect(document.querySelector('[data-testid="editor-source"]')).not.toBeNull());
    const source = document.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')!;
    source.value = "# Saved by the key\n";
    source.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(press("s", { metaKey: true }, source).defaultPrevented).toBe(true);
    await settled(() => expect(api.calls.filter((call) => call.method === "PUT")).toHaveLength(1));
    const put = api.calls.find((call) => call.method === "PUT")!;
    expect(put.path).toBe("/api/tasks/TCK-0001/desc");
    expect(JSON.parse(String(put.body))).toMatchObject({ content: "# Saved by the key\n" });
  },
  "docs-edit": async () => {
    await docsPage();
    press("e");
    await settled(() =>
      expect(document.querySelector('[data-testid="editor-source"]')?.getAttribute("data-tab")).toBe("a.md"),
    );
  },
  "docs-save": async () => {
    await docsPage();
    press("e");
    await settled(() => expect(document.querySelector('[data-testid="editor-source"]')).not.toBeNull());
    const source = document.querySelector<HTMLTextAreaElement>('[data-testid="editor-source"]')!;
    source.value = "# Saved by the key\n";
    source.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(press("s", { metaKey: true }, source).defaultPrevented).toBe(true);
    await settled(() => expect(api.calls.filter((call) => call.method === "PUT")).toHaveLength(1));
    const put = api.calls.find((call) => call.method === "PUT")!;
    expect(put.path).toBe("/api/docs/file");
    expect(JSON.parse(String(put.body))).toEqual({ path: "a.md", hash: "h", content: "# Saved by the key\n" });
  },
  "detail-escape": async () => {
    await detail();
    expect(press("Escape").defaultPrevented).toBe(true);
    expect(location.pathname).toBe("/TCK/board");
  },
};

describe("the shortcut sheet is driven, row by row (TCK-4mks)", () => {
  it("every sheet row has exactly one driver (and no driver outlives its row)", () => {
    expect(Object.keys(drivers).sort()).toEqual(shortcuts.map((row) => row.id).sort());
    expect(new Set(shortcuts.map((row) => row.id)).size).toBe(shortcuts.length); // ids are unique
  });

  it.each(shortcuts.map((row) => [row.id, row.keys] as const))("%s (%s)", async (id) => {
    const driver = drivers[id];
    if (!driver) throw new Error(`no driver for sheet row ${id}`);
    await driver();
  });
});

describe("ShortcutHelp renders lib/shortcuts.ts", () => {
  it("each section lists its rows' keys and descriptions, in order", () => {
    help.open = true;
    const harness = mountInto(ShortcutHelp, {});
    cleanup = harness.destroy;
    const sections = [...harness.target.querySelectorAll('[data-testid="shortcut-help"] section')];
    expect(sections.map((section) => section.querySelector("h3")?.textContent)).toEqual([
      "Board",
      "Questions",
      "Question page",
      "Everywhere",
    ]);
    const scopes = ["board", "questions", "question", "global"] as const;
    sections.forEach((section, index) => {
      const rows = [...section.querySelectorAll("p")].map((p) => [
        p.querySelector("kbd")?.textContent,
        p.querySelector("span")?.textContent,
      ]);
      expect(rows).toEqual(shortcutsIn(scopes[index]!).map((row) => [row.keys, row.description]));
    });
  });
});
