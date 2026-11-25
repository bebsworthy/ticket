// Ticket references (TCK-ag4w): which ids count, the chips over tracked
// text (same words, same anchors, comments across a chip), one request for
// all the texts of a page, live titles and statuses, and the link menu.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RefRow } from "../src/api/refs.ts";
import type { CommentView, LinkIds } from "../src/api/types.ts";
import CommentableDoc from "../src/components/CommentableDoc.svelte";
import MarkdownView from "../src/components/MarkdownView.svelte";
import TicketRefMenu from "../src/components/TicketRefMenu.svelte";
import { applyOverlays } from "../src/lib/commentDoc.ts";
import { RenderContext, type RenderedLeaf } from "../src/lib/markdown/anchor.ts";
import { renderDocument } from "../src/lib/markdown/render.ts";
import { candidateIds, findTicketRefs, wrapTicketRefs, type RefPass } from "../src/lib/markdown/ticketRefs.ts";
import { refMenu } from "../src/lib/refMenu.svelte.ts";
import type { TicketRefs } from "../src/lib/ticketRefs.svelte.ts";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";
import { captureDefault, envelopeError, fakeApi, mountInto, navigate, ok, settled, type FakeApi } from "./helpers.ts";

const found = (text: string): string[] => findTicketRefs(text, "TCK").map((ref) => ref.id);

describe("which ids count", () => {
  it.each<[string, string[]]>([
    ["see TCK-k3v9.", ["TCK-k3v9"]],
    ["(TCK-k3v9), TCK-0116; “TCK-a1”", ["TCK-k3v9", "TCK-0116", "TCK-a1"]],
    ["feat(TCK-k3v9): x", ["TCK-k3v9"]],
    ["TCK-k3v9's plan", ["TCK-k3v9"]],
    ["TCK-a111/TCK-b222", ["TCK-a111", "TCK-b222"]],
    ["TCK-k3v9-Some_Title", []], // a folder name
    ["TCK-k3v9.md", []],
    ["docs/tasks/TCK-k3v9", []],
    ["TCK-k3v9/spec.md", []],
    ["https://x.test/TCK-k3v9?a=TCK-a111&b", []],
    ["a@TCK-k3v9 TCK-k3v9@host", []],
    ["XTCK-k3v9 x-TCK-k3v9 _TCK-k3v9", []],
    ["TCK-K3V9 tck-k3v9 TCK-k TCK-", []],
    ["ABC-k3v9", []],
    // Letters only (TCK-xm9z): four or five, and never a plain word.
    ["TCK-mapk and TCK-mapks", ["TCK-mapk", "TCK-mapks"]],
    ["mapk mapks the server has recent changes, re-sent, safe-keep", []],
  ])("%s", (text, ids) => {
    expect(found(text)).toEqual(ids);
  });

  it("no pattern from a strange code", () => {
    expect(findTicketRefs("a.*-k3v9", "a.*")).toEqual([]);
    expect(candidateIds("a.*-k3v9", "a.*")).toEqual([]);
  });

  it("the ids to ask for: once each, markup around them or not", () => {
    expect(candidateIds("_TCK-b2_ **TCK-a1** TCK-b2 `TCK-c3`", "TCK")).toEqual(["TCK-a1", "TCK-b2", "TCK-c3"]);
  });
});

// --- the chips ------------------------------------------------------------------------

const ROWS: RefRow[] = [
  { ref: "TCK-k3v9", id: "TCK-k3v9", title: 'Cache <img src=x onerror="boom()">', status: "doing", deleted: false },
  { ref: "TCK-0116", id: "TCK-a111", title: "Parents", status: "done", deleted: false },
  { ref: "TCK-dead", id: "TCK-dead", title: "Gone", status: "todo", deleted: true },
];

function pass(overrides: Partial<RefPass> = {}): RefPass {
  return {
    code: "TCK",
    row: (id) => ROWS.find((row) => row.ref === id),
    menu: true,
    onopen: vi.fn(),
    onmenu: vi.fn(),
    ...overrides,
  };
}

function render(source: string, over?: RefPass): { root: HTMLElement; doc: string; leaves: RenderedLeaf[] } {
  const result = renderDocument(source, document);
  const leaves = over ? wrapTicketRefs(result.leaves, over) : result.leaves;
  document.body.append(result.root);
  return { root: result.root, doc: result.doc, leaves };
}

const DOC = [
  "# About TCK-k3v9",
  "",
  "Start 😀 \\* &amp; TCK-k3v9 and **bold TCK-0116**, then TCK-nope. é end.",
  "",
  "- [TCK-k3v9](https://x.test) and https://x.test/TCK-k3v9",
  "- `TCK-k3v9` and [TCK-k3v9](javascript:x)",
  "",
  "```",
  "TCK-k3v9",
  "```",
  "",
  "<div>TCK-k3v9</div>",
  "",
  "| a | b |",
  "| --- | --- |",
  "| TCK-dead | TCK-k3v9/TCK-0116 |",
  "",
].join("\n");

describe("the chips", () => {
  afterEach(() => document.body.replaceChildren());

  it("known ids link, canonical or legacy; code, links, HTML and unknown ids stay text", () => {
    const { root } = render(DOC, pass());
    const chips = [...root.querySelectorAll<HTMLElement>(".tref")];
    expect(chips.map((chip) => chip.textContent)).toEqual([
      "TCK-k3v9", "TCK-k3v9", "TCK-0116", "TCK-dead", "TCK-k3v9", "TCK-0116",
    ]);
    expect(chips.map((chip) => chip.querySelector("a")!.getAttribute("href"))).toEqual([
      "/TCK/t/TCK-k3v9", "/TCK/t/TCK-k3v9", "/TCK/t/TCK-a111", "/TCK/t/TCK-dead", "/TCK/t/TCK-k3v9", "/TCK/t/TCK-a111",
    ]);
    expect(root.querySelectorAll("a .tref, code .tref, pre .tref, .raw-inline .tref, .raw-html .tref")).toHaveLength(0);
    expect(chips[2]!.querySelector("a")!.title).toBe("TCK-a111 · Parents — done");
    expect(chips[2]!.querySelector("a")!.getAttribute("aria-label")).toBe("TCK-0116: Parents (done)");
    expect(chips[2]!.style.getPropertyValue("--st")).toBe("var(--tk-status-done)");
  });

  it("a deleted ticket links without a menu; no menu at all when asked", () => {
    const { root } = render(DOC, pass());
    const dead = root.querySelector('[data-ref="TCK-dead"]')!;
    expect(dead.hasAttribute("data-deleted")).toBe(true);
    expect(dead.querySelector("button")).toBeNull();
    expect(dead.querySelector("a")!.title).toBe("TCK-dead · Gone — deleted");
    expect(root.querySelectorAll(".tref button")).toHaveLength(5);
    expect(render(DOC, pass({ menu: false })).root.querySelectorAll(".tref button")).toHaveLength(0);
  });

  it("a title is an attribute, never markup", () => {
    const { root } = render(DOC, pass());
    expect(root.querySelector("img")).toBeNull();
    expect(root.querySelector(".tref a")!.getAttribute("title")).toContain("<img src=x");
  });

  it("the text and its blocks are the same with and without", () => {
    const plain = render(DOC);
    const chipped = render(DOC, pass());
    expect(chipped.root.textContent).toBe(plain.root.textContent);
    expect(chipped.leaves.map((leaf) => leaf.node.data).join("")).toBe(plain.leaves.map((leaf) => leaf.node.data).join(""));
    for (const leaf of chipped.leaves) {
      expect(chipped.root.contains(leaf.node)).toBe(true);
      expect(leaf.block.contains(leaf.node)).toBe(true);
      expect(leaf.align.rChars.join("")).toBe(leaf.node.data);
      if (leaf.align.verbatim) expect(chipped.doc.slice(leaf.srcStart, leaf.srcEnd)).toBe(leaf.node.data);
    }
  });

  it("every selection anchors to the same span", () => {
    const plain = render(DOC);
    const chipped = render(DOC, pass());
    const contexts = [plain, chipped].map((one) => new RenderContext(one.doc, one.leaves));
    const total = plain.leaves.reduce((sum, leaf) => sum + leaf.node.data.length, 0);
    const point = (leaves: RenderedLeaf[], at: number, end: boolean): [Text, number] => {
      let left = at;
      for (const leaf of leaves) {
        const size = leaf.node.data.length;
        if (left < size || (end && left === size)) return [leaf.node, left];
        left -= size;
      }
      const last = leaves.at(-1)!.node;
      return [last, last.data.length];
    };
    // Every start and end around the prose (the surrogate pair's halves are
    // no place for a selection to end).
    let checked = 0;
    for (let start = 0; start < total; start += 1) {
      for (const length of [1, 3, 9, 30]) {
        const end = Math.min(total, start + length);
        const spans = [plain, chipped].map((one, i) => {
          const range = document.createRange();
          range.setStart(...point(one.leaves, start, false));
          range.setEnd(...point(one.leaves, end, true));
          return contexts[i]!.selectionToAnchor(range);
        });
        expect(spans[1]).toEqual(spans[0]);
        checked += 1;
      }
    }
    expect(checked).toBeGreaterThan(400);
  });

  const row = (id: string, from: string, to: string): CommentView =>
    ({
      id,
      date: "2026-08-24T18:00:00Z",
      target: "desc",
      target_revision: "aaaa1111aaaa1111",
      from,
      to,
      src_text: "",
      text: "a comment",
      status: "open",
      drifted: false,
    }) as CommentView;

  it.each<[string, number, number, string]>([
    ["across the id", 5, 25, "and TCK-k3v9 goes on"],
    ["part of it", 9, 14, "TCK-k"],
    ["from inside it", 14, 23, "3v9 goes "],
    ["exactly it", 9, 17, "TCK-k3v9"],
    ["beside it", 1, 9, "One and "],
  ])("a comment %s marks its words, and a selection there anchors back", (_name, from, to, text) => {
    const source = "One and TCK-k3v9 goes on.\n";
    const { root, doc, leaves } = render(source, pass());
    const ctx = applyOverlays(new RenderContext(doc, leaves), document, [row("c-1", `L1-C${from}`, `L1-C${to}`)]);
    const marked = [...root.querySelectorAll("mark")]
      .map((mark) => [...mark.childNodes].filter((node) => node.nodeType === 3).map((node) => node.textContent).join(""))
      .join("");
    expect(marked).toBe(text);
    expect(root.querySelectorAll(".cmt-marker")).toHaveLength(1);
    expect(root.querySelectorAll(".tref a")).toHaveLength(1);
    const pieces = ctx.leaves.filter((leaf) => leaf.node.parentElement!.closest("mark"));
    const range = document.createRange();
    range.setStart(pieces[0]!.node, 0);
    range.setEnd(pieces.at(-1)!.node, pieces.at(-1)!.node.data.length);
    expect(ctx.selectionToAnchor(range)).toEqual({ from: `L1-C${from}`, to: `L1-C${to}`, src_text: text });
  });

  it("a click opens the canonical ticket and reaches nothing around it; the browser keeps modified clicks", () => {
    const opened = vi.fn();
    const outer = vi.fn();
    const { root } = render("See TCK-0116.", pass({ onopen: opened }));
    root.addEventListener("click", outer);
    const link = root.querySelector<HTMLAnchorElement>(".tref a")!;
    link.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    expect(opened).toHaveBeenCalledWith("TCK-a111");
    for (const init of [{ metaKey: true }, { ctrlKey: true }, { shiftKey: true }]) {
      const event = new MouseEvent("click", { bubbles: true, cancelable: true, ...init });
      link.addEventListener("click", (e) => { expect(e.defaultPrevented).toBe(false); e.preventDefault(); }, { once: true });
      link.dispatchEvent(event);
    }
    expect(opened).toHaveBeenCalledTimes(1);
    expect(outer).not.toHaveBeenCalled();
  });

  it("a comment's marker inside the link opens the thread, not the ticket", () => {
    const opened = vi.fn();
    const outer = vi.fn();
    const { root, doc, leaves } = render("See TCK-k3v9.", pass({ onopen: opened }));
    applyOverlays(new RenderContext(doc, leaves), document, [row("c-1", "L1-C5", "L1-C13")]);
    root.addEventListener("click", outer);
    const marker = root.querySelector<HTMLElement>(".tref a .cmt-marker")!;
    const event = new MouseEvent("click", { bubbles: true, cancelable: true });
    marker.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true); // the link is not followed
    expect(outer).toHaveBeenCalledTimes(1);
    expect(opened).not.toHaveBeenCalled();
  });

  it("the end of a drag that selected the id opens nothing", () => {
    const opened = vi.fn();
    const { root } = render("See TCK-k3v9 now.", pass({ onopen: opened }));
    const link = root.querySelector<HTMLAnchorElement>(".tref a")!;
    document.getSelection()!.selectAllChildren(root);
    expect(captureClick(link)).toBe(true);
    expect(opened).not.toHaveBeenCalled();
    document.getSelection()!.removeAllRanges();
    captureClick(link);
    expect(opened).toHaveBeenCalledTimes(1);
  });
});

function captureClick(el: Element): boolean {
  const event = new MouseEvent("click", { bubbles: true, cancelable: true });
  el.dispatchEvent(event);
  return event.defaultPrevented;
}

// --- mounted ------------------------------------------------------------------------------

let cleanup: Array<() => void> = [];
let api: FakeApi;
const ticket = (id: string, title: string, status = "todo", deleted = false): never =>
  ({ id, title, status, deleted_at: deleted ? "2026-08-24T18:00:00Z" : null }) as never;

beforeEach(() => {
  resetQueries();
  navigate("/TCK/t/TCK-0001");
  api = fakeApi({
    tasks: [ticket("TCK-0001", "Host"), ticket("TCK-0002", "Second", "doing"), ticket("TCK-0003", "Third")],
  });
});
afterEach(async () => {
  for (const done of cleanup) done();
  cleanup = [];
  refMenu.open = null;
  await Promise.resolve();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

const REFS: TicketRefs = { code: "TCK", self: "TCK-0001" };
function mounted(source: string, refs: TicketRefs | undefined = REFS): HTMLElement {
  const harness = mountInto(MarkdownView, { source, refs });
  cleanup.push(harness.destroy);
  return harness.target;
}
function mountedDoc(content: string, props: Record<string, unknown> = {}): HTMLElement {
  const harness = mountInto(CommentableDoc, { id: "TCK-0001", code: "TCK", target: "desc", content, refs: REFS, ...props } as never);
  cleanup.push(harness.destroy);
  return harness.target;
}
const asked = (): string[] => api.calls.filter((call) => call.path === "/api/refs").map((call) => call.search);
const chip = (root: ParentNode, id: string): HTMLElement => root.querySelector(`.tref[data-ref="${id}"]`) as HTMLElement;

describe("the texts of a page", () => {
  it("ask once, together; never for themselves, nothing for a text without ids", async () => {
    const one = mounted("TCK-0002 and TCK-0001 and TCK-9999");
    const two = mountedDoc("Also TCK-0002, TCK-0003.\n");
    mounted("no ids here");
    await settled(() => expect(one.querySelector(".tref")).not.toBeNull());
    expect(asked()).toEqual(["?id=TCK-0001&id=TCK-0002&id=TCK-0003&id=TCK-9999"]);
    expect([...one.querySelectorAll(".tref")].map((el) => el.textContent)).toEqual(["TCK-0002"]);
    expect([...two.querySelectorAll(".tref")].map((el) => el.textContent)).toEqual(["TCK-0002", "TCK-0003"]);
    expect(one.textContent).toContain("TCK-0002 and TCK-0001 and TCK-9999");
  });

  it("ask again only for an id nobody asked about", async () => {
    const one = mounted("TCK-0002");
    await settled(() => expect(chip(one, "TCK-0002")).not.toBeNull());
    const two = mounted("TCK-0002 again");
    await settled(() => expect(chip(two, "TCK-0002")).not.toBeNull());
    expect(asked()).toHaveLength(1);
    const three = mounted("TCK-0003");
    await settled(() => expect(chip(three, "TCK-0003")).not.toBeNull());
    expect(asked()[1]).toBe("?id=TCK-0002&id=TCK-0003");
    expect(asked()).toHaveLength(2);
  });

  it("nothing without `refs`", async () => {
    const plain = mountInto(MarkdownView, { source: "TCK-0002" });
    cleanup.push(plain.destroy);
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(asked()).toEqual([]);
    expect(plain.target.querySelector(".tref")).toBeNull();
  });

  it("a task event repaints the chips in place", async () => {
    const root = mountedDoc("See TCK-0002.\n");
    await settled(() => expect(chip(root, "TCK-0002")).not.toBeNull());
    const before = chip(root, "TCK-0002");
    (api.tasks[1] as { title: string; status: string }).title = "Second, renamed";
    (api.tasks[1] as { title: string; status: string }).status = "done";
    await invalidate("/api/refs");
    await settled(() => expect(before.querySelector("a")!.title).toBe("TCK-0002 · Second, renamed — done"));
    expect(before.style.getPropertyValue("--st")).toBe("var(--tk-status-done)");
    expect(chip(root, "TCK-0002")).toBe(before);
  });

  it("a failed request leaves the text", async () => {
    vi.unstubAllGlobals();
    api = fakeApi({}, (url) => (url.pathname === "/api/refs" ? envelopeError(500, "error", "no") : null));
    const root = mounted("See TCK-0002.");
    await settled(() => expect(asked()).toHaveLength(1));
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(root.textContent?.trim()).toBe("See TCK-0002.");
    expect(root.querySelector(".tref")).toBeNull();
  });

  it("the preview of a text being edited keeps its chips, and asks when it rests", async () => {
    const root = mountedDoc("See TCK-0002.\n", { locked: true });
    expect(asked()).toEqual([]);
    await settled(() => expect(chip(root, "TCK-0002")).not.toBeNull());
    expect(asked()).toHaveLength(1);
  });

  it("no menu on a read-only ticket or without one to link", async () => {
    const readonly = mounted("TCK-0002", { ...REFS, readonly: true });
    const nowhere = mounted("TCK-0002", { code: "TCK" });
    const usual = mounted("TCK-0002");
    await settled(() => expect(chip(usual, "TCK-0002")).not.toBeNull());
    expect([readonly, nowhere, usual].map((root) => root.querySelectorAll(".tref button").length)).toEqual([0, 0, 1]);
  });

  it("a click asks the host, else goes to the ticket's page", async () => {
    const onopen = vi.fn();
    const peek = mounted("TCK-0002", { ...REFS, onopen });
    const page = mounted("TCK-0003");
    await settled(() => expect(chip(page, "TCK-0003")).not.toBeNull());
    captureDefaultOf(chip(peek, "TCK-0002").querySelector("a")!);
    expect(onopen).toHaveBeenCalledWith("TCK-0002");
    expect(location.pathname).toBe("/TCK/t/TCK-0001");
    captureDefaultOf(chip(page, "TCK-0003").querySelector("a")!);
    expect(location.pathname).toBe("/TCK/t/TCK-0003");
  });

  it("a comment across an id opens its thread; the id still opens the ticket", async () => {
    const comments = [
      { id: "c-1", date: "2026-08-24T18:00:00Z", target: "desc", target_revision: "a", from: "L1-C1", to: "L1-C20", src_text: "See TCK-0002 please", text: "why TCK-0003?", status: "open", drifted: false },
    ];
    const root = mountedDoc("See TCK-0002 please do.\n", { comments, refs: { ...REFS, onopen: vi.fn() } });
    await settled(() => expect(chip(root, "TCK-0002")?.querySelector("mark")).toBeTruthy());
    expect([...root.querySelectorAll("mark")].map((mark) => mark.firstChild!.textContent)).toEqual(["See ", "TCK-0002", " please"]);
    captureDefault(root.querySelector("mark")!);
    const thread = document.querySelector('[data-testid="thread-text"]')!;
    await settled(() => expect(chip(thread, "TCK-0003")).not.toBeNull()); // threads have chips too
  });
});

function captureDefaultOf(el: Element): void {
  const event = new MouseEvent("click", { bubbles: true, cancelable: true });
  el.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(true);
  flushSync();
}

// --- the menu -------------------------------------------------------------------------------

describe("the link menu", () => {
  let links: LinkIds;
  let answer: (body: { kind: string; other: string }) => Response;
  let posts: Array<{ kind: string; other: string }>;

  beforeEach(() => {
    vi.unstubAllGlobals();
    links = { blocks: [], blocked_by: [], related: [], parent: null, children: [] };
    posts = [];
    answer = (body) => ok({ action: "added", from: "TCK-0001", kind: body.kind, to: body.other });
    api = fakeApi(
      { tasks: [ticket("TCK-0001", "Host"), ticket("TCK-0002", "Second", "doing")] },
      (url, init) => {
        if (url.pathname === "/api/tasks/TCK-0001/links") {
          const body = JSON.parse(String(init?.body)) as { kind: string; other: string };
          posts.push(body);
          return answer(body);
        }
        if (url.pathname === "/api/tasks/TCK-0001") return ok({ ticket: ticket("TCK-0001", "Host"), links });
        return null;
      },
    );
    const menu = mountInto(TicketRefMenu, {});
    cleanup.push(menu.destroy);
  });

  const item = (kind: string): HTMLElement => document.querySelector(`[data-testid="ref-menu-${kind}"]`) as HTMLElement;
  const menu = (): HTMLElement | null => document.querySelector('[data-testid="ref-menu"]');

  async function open(): Promise<HTMLElement> {
    const root = mounted("See TCK-0002.");
    await settled(() => expect(chip(root, "TCK-0002")).not.toBeNull());
    const more = chip(root, "TCK-0002").querySelector<HTMLButtonElement>("button")!;
    more.focus();
    captureDefaultOf(more);
    await settled(() => expect(menu()).not.toBeNull());
    await settled(() => expect(api.calls.some((call) => call.path === "/api/tasks/TCK-0001")).toBe(true));
    return root;
  }
  const pick = (kind: string): void => {
    item(kind).dispatchEvent(new PointerEvent("pointerup", { bubbles: true }));
    item(kind).click();
    flushSync();
  };

  it("names both tickets and offers the four kinds", async () => {
    await open();
    expect(menu()!.textContent).toContain("Second");
    expect(menu()!.textContent?.replace(/\s+/g, " ")).toContain("Link TCK-0001 as");
    expect([...menu()!.querySelectorAll('[role="menuitemcheckbox"]')].map((el) => el.textContent?.trim())).toEqual([
      "Related to TCK-0002", "Blocks TCK-0002", "Blocked by TCK-0002", "Child of TCK-0002",
    ]);
  });

  it.each(["related", "blocks", "blocked-by", "parent"])("%s goes through the links route and is ticked", async (kind) => {
    await open();
    answer = (body) => {
      if (kind === "related") links.related = ["TCK-0002"];
      if (kind === "blocks") links.blocks = ["TCK-0002"];
      if (kind === "blocked-by") links.blocked_by = ["TCK-0002"];
      if (kind === "parent") links.parent = "TCK-0002";
      return ok({ action: "added", from: "TCK-0001", kind: body.kind, to: body.other });
    };
    pick(kind);
    await settled(() => expect(item(kind).getAttribute("aria-checked")).toBe("true"));
    expect(posts).toEqual([{ kind, other: "TCK-0002" }]);
    expect(menu()).not.toBeNull(); // open, so the tick is read
    pick(kind); // linked already: nothing to add
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(posts).toHaveLength(1);
  });

  it("shows what is linked, a parent to be replaced, and refuses its own child", async () => {
    links = { blocks: [], blocked_by: ["TCK-0002"], related: [], parent: "TCK-0007", children: ["TCK-0002"] };
    await open();
    await settled(() => expect(item("blocked-by").getAttribute("aria-checked")).toBe("true"));
    expect(item("blocked-by").textContent).toContain("linked");
    expect(item("related").getAttribute("aria-checked")).toBe("false");
    expect(item("parent").hasAttribute("data-disabled")).toBe(true);
    links = { ...links, children: [] };
    cleanup.pop()?.();
    refMenu.open = null;
    flushSync();
    await open();
    await settled(() => expect(item("parent").textContent).toContain("replaces TCK-0007"));
  });

  it("a cycle warning reads as the server worded it; so does a refusal", async () => {
    await open();
    const warning = "⚠ blocks cycle detected: TCK-0001 → TCK-0002 → TCK-0001";
    answer = (body) => ok({ action: "added", from: "TCK-0001", kind: body.kind, to: body.other, cycle: [], warning });
    pick("blocks");
    await settled(() => expect(document.querySelector('[data-testid="ref-menu-note"]')?.textContent).toBe(warning));
    answer = () => envelopeError(409, "conflict", "link already exists");
    pick("related");
    await settled(() => expect(document.querySelector('[data-testid="ref-menu-error"]')?.textContent).toBe("link already exists"));
    expect(document.querySelector('[data-testid="ref-menu-note"]')).toBeNull();
  });

  it("Escape closes it and focus returns to the chip that stands there now", async () => {
    const root = await open();
    chip(root, "TCK-0002").replaceWith(chip(root, "TCK-0002").cloneNode(true)); // a re-render
    await settled(() => expect(document.activeElement).toBe(item("related")));
    document.activeElement!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    await settled(() => expect(menu()).toBeNull());
    await settled(() => expect(document.activeElement).toBe(chip(root, "TCK-0002").querySelector("button")));
  });
});
