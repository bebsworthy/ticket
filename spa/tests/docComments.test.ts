// Comments on project documents (TCK-qg4r) over jsdom: where a selection in a
// rendered document anchors, what moves under a draft, which comments show,
// and the Docs pages around them. The server's half is tests/server/api/
// doc_comments.rs, the whole flow in a browser e2e/doc-comments.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import CommentableDoc from "../src/components/CommentableDoc.svelte";
import type { DocComment, DocEntry } from "../src/api/projectDocs.ts";
import { sameSpan } from "../src/lib/commentDoc.ts";
import { documentComments, textChanged } from "../src/lib/commentSubject.ts";
import { extractAnchorText, parseAnchor } from "../src/lib/markdown/anchor.ts";
import type { PageHooks } from "../src/lib/markdown/render.ts";
import { renderSource } from "../src/lib/markdown/source.ts";
import { folderCounts, othersCommented, tooManyCells } from "../src/lib/projectDocs.ts";
import { refreshDocList } from "../src/lib/projectDocs.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";
import { ApiError } from "../src/api/envelope.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, type FakeApi } from "./helpers.ts";

const PATH = "docs/a.md";

const comment = (extra: Partial<DocComment> = {}): DocComment => ({
  id: "c-1",
  path: PATH,
  from: "L3-C5",
  to: "L3-C8",
  src_text: "cat",
  text: "about the cat",
  status: "open",
  drifted: false,
  file_missing: false,
  date: "2026-08-24T19:00:00Z",
  ...extra,
});

const hooks: PageHooks = {
  resolveLink: (href) => ({ kind: "page", href: `/TCK/docs/${href}` }),
  resolveImage: () => null,
};

const at = (target: ParentNode, testid: string): HTMLElement | null =>
  target.querySelector<HTMLElement>(`[data-testid="${testid}"]`);

async function until(predicate: () => void): Promise<void> {
  await vi.waitFor(() => {
    flushSync();
    predicate();
  });
}

function textNode(root: ParentNode, needle: string): { node: Text; start: number } {
  const walker = document.createTreeWalker(root as Node, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    const start = node.data.indexOf(needle);
    if (start >= 0) return { node, start };
  }
  throw new Error(`no text ${needle}`);
}

/** Select from the start of `from` to the end of `to` in the document. */
function select(target: ParentNode, from: string, to = from): void {
  const host = target.querySelector(".cdoc-host")!;
  const [first, last] = [textNode(host, from), textNode(host, to)];
  const range = document.createRange();
  range.setStart(first.node, first.start);
  range.setEnd(last.node, last.start + to.length);
  const selection = document.getSelection()!;
  selection.removeAllRanges();
  selection.addRange(range);
  document.dispatchEvent(new Event("selectionchange"));
  flushSync();
}

async function compose(target: ParentNode, from: string, to = from, text = "why?"): Promise<void> {
  select(target, from, to);
  at(target, "comment-action")!.click();
  flushSync();
  if (text !== "") write(target, text);
}

function write(target: ParentNode, text: string): void {
  const area = at(target, "comment-composer-text") as HTMLTextAreaElement;
  area.value = text;
  area.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

const draft = (target: ParentNode): string | undefined =>
  (at(target, "comment-composer-text") as HTMLTextAreaElement | null)?.value;
const save = (target: ParentNode): HTMLButtonElement => at(target, "comment-composer-save") as HTMLButtonElement;

afterEach(() => {
  vi.unstubAllGlobals();
  document.getSelection()?.removeAllRanges();
  document.body.replaceChildren();
});

// --- anchors --------------------------------------------------------------------------

describe("a selection in a project document", () => {
  const DOC = [
    "---",
    "name: guide",
    "---",
    "",
    "Before <!-- secret --> after.",
    "",
    "<!-- a whole",
    "block -->",
    "",
    '<a id="old"></a>Here it was.',
    "",
    "One<br>two *three*.[^1]",
    "",
    "| a | b |",
    "|---|---|",
    "| x<br>y | z |",
    "",
    "[^1]: The note.",
    "",
  ].join("\n");

  /** The span a comment is sent with, and what the source has there. */
  async function anchored(from: string, to: string, content = DOC, plain = false): Promise<string> {
    const bodies: { from: string; to: string }[] = [];
    vi.stubGlobal("fetch", vi.fn((_url: string, init: RequestInit) => {
      bodies.push(JSON.parse(String(init.body)));
      return Promise.resolve(ok(comment()));
    }));
    const { target, destroy } = mountInto(CommentableDoc, {
      subject: documentComments("TCK", PATH),
      content,
      revision: "h1",
      page: hooks,
      plain,
    });
    await compose(target, from, to);
    const quote = at(target, "comment-composer-quote")!.textContent!;
    save(target).click();
    await until(() => expect(bodies).toHaveLength(1));
    destroy();
    const { from: start, to: end } = bodies[0]!;
    const text = extractAnchorText(content, parseAnchor(start), parseAnchor(end))!;
    expect(quote).toBe(text.split("\n").map((line) => `> ${line}`).join(""));
    return text;
  }

  it.each([
    ["name", "guide", "name: guide"],
    ["guide", "Before", "guide\n---\n\nBefore"],
    ["Before", "after", "Before <!-- secret --> after"],
    ["after", "Here", 'after.\n\n<!-- a whole\nblock -->\n\n<a id="old"></a>Here'],
    ["Here", "was", "Here it was"],
    ["One", "two", "One<br>two"],
    ["two", "three", "two *three"],
    ["x", "z", "x<br>y | z"],
    ["The", "note", "The note"],
    ["three", "note", "three*.[^1]\n\n| a | b |\n|---|---|\n| x<br>y | z |\n\n[^1]: The note"],
  ])("%s … %s", async (from, to, source) => {
    expect(await anchored(from, to)).toBe(source);
  });

  it("a triple click, which ends at the next block's hidden text, takes the block alone", async () => {
    const { target, destroy } = mountInto(CommentableDoc, {
      subject: documentComments("TCK", PATH),
      content: "A paragraph.\n\n<!-- hidden -->\n\nMore.\n",
      revision: "h1",
      page: hooks,
    });
    const host = target.querySelector(".cdoc-host")!;
    const range = document.createRange();
    range.setStart(textNode(host, "A paragraph").node, 0);
    range.setEnd(textNode(host, "hidden").node, 0);
    const selection = document.getSelection()!;
    selection.removeAllRanges();
    selection.addRange(range);
    document.dispatchEvent(new Event("selectionchange"));
    flushSync();
    at(target, "comment-action")!.click();
    flushSync();
    expect(at(target, "comment-composer-quote")!.dataset.range).toBe("L1-C1→L1-C13");
    destroy();
  });

  it("the source of one too dense to render: every line as it is", async () => {
    expect(await anchored("guide", "block", DOC, true)).toBe(
      "guide\n---\n\nBefore <!-- secret --> after.\n\n<!-- a whole\nblock",
    );
    expect(await anchored("x<br>y", "z", DOC, true)).toBe("x<br>y | z");
    const { root, doc, leaves } = renderSource("a😀b\n\n  c\n", document);
    expect([...root.children].map((line) => line.textContent)).toEqual(["a😀b", "", "  c"]);
    expect(leaves.map((leaf) => doc.slice(leaf.srcStart, leaf.srcEnd))).toEqual(["a😀b", "  c"]);
    expect(renderSource("", document).root.children).toHaveLength(0);
  });
});

describe("comments in a project document", () => {
  const show = (content: string, comments: DocComment[]) =>
    mountInto(CommentableDoc, { subject: documentComments("TCK", PATH), content, revision: "h1", page: hooks, comments });

  it("each has a marker: on hidden text, past the end, where nothing is shown", () => {
    const doc = "One.\n\n<!-- hidden words -->\n\nTwo.\n";
    const { target, destroy } = show(doc, [
      comment({ id: "c-hidden", from: "L3-C6", to: "L3-C12", src_text: "hidden" }),
      comment({ id: "c-drift", from: "L9-C1", to: "L9-C4", src_text: "gone", drifted: true }),
      comment({ id: "c-other", path: "docs/b.md" }),
    ]);
    const markers = [...target.querySelectorAll<HTMLElement>("[data-testid='comment-marker']")];
    expect(markers.map((el) => el.dataset.commentId).sort()).toEqual(["c-drift", "c-hidden"]);
    for (const marker of markers) expect(marker.closest(".md-hidden")).toBeNull();
    destroy();
    const empty = show("<!-- only this -->\n", [comment({ from: "L1-C6", to: "L1-C10", src_text: "only" })]);
    expect(empty.target.querySelectorAll("[data-testid='comment-marker']")).toHaveLength(1);
    empty.destroy();
  });

  it("a link under a comment is followed; its marker opens the thread", async () => {
    navigate("/TCK/docs/docs/a.md");
    const { target, destroy } = show("See [the plan](plan.md) now.\n", [
      comment({ from: "L1-C6", to: "L1-C14", src_text: "the plan" }),
    ]);
    const marker = target.querySelector<HTMLElement>("[data-testid='comment-marker']")!;
    marker.click();
    await until(() => expect(at(target, "comment-thread")).not.toBeNull());
    expect(location.pathname).toBe("/TCK/docs/docs/a.md");
    at(target, "thread-dismiss")!.click();
    flushSync();
    target.querySelector<HTMLElement>("mark")!.click();
    flushSync();
    expect(location.pathname).toBe("/TCK/docs/plan.md");
    expect(at(target, "comment-thread")).toBeNull();
    destroy();
  });

  it("a closed one shows its note; there is no asset to insert", async () => {
    const { target, destroy } = mountInto(CommentableDoc, {
      subject: documentComments("TCK", PATH),
      content: "# A\n\nThe cat sat.\n",
      revision: "h1",
      page: hooks,
      comments: [comment({ status: "closed", note: "done in 12ab", closed_by: "agent:x", closed_at: "2026-08-25T10:00:00Z" })],
    });
    target.querySelector<HTMLElement>("mark")!.click();
    await until(() => expect(at(target, "comment-note")?.textContent).toBe("Note done in 12ab"));
    expect(at(target, "comment-note")!.title).toMatch(/^agent:x · /);
    expect(at(target, "thread-meta")!.textContent).toContain("a.md");
    at(target, "thread-edit")!.click();
    flushSync();
    expect(at(target, "thread-edit-text")).not.toBeNull();
    expect(at(target, "thread-edit-asset")).toBeNull();
    destroy();
  });
});

// --- the text moves under a draft -------------------------------------------------------

describe("sameSpan", () => {
  const span = { from: "L3-C1", to: "L3-C4", src_text: "cat" };
  it.each([
    ["the same text", "a\n\ncat x\n", true],
    ["a change on a later line", "a\n\ncat x\n\nmore\n", true],
    ["a change in its line", "a\n\ncat y\n", false],
    ["a change before it, the same quote there", "b\n\ncat x\n", false],
    ["another quote", "a\n\ndog x\n", false],
    ["shorter", "a\n", false],
  ])("%s", (_name, now, same) => {
    expect(sameSpan("a\n\ncat x\n", now, span)).toBe(same);
  });

  it("textChanged: the server's refusal only", () => {
    const refusal = (details: unknown) => new ApiError(409, "conflict", "moved", details);
    expect(textChanged(refusal({ reason: "document_changed" }))).toBe(true);
    expect(textChanged(refusal(null))).toBe(false);
    expect(textChanged(new Error("x"))).toBe(false);
  });
});

// --- the pages ------------------------------------------------------------------------

interface File {
  text?: string;
  hash?: string;
  /** Not sent as a document. */
  large?: boolean;
}
let files: Record<string, File>;
let excluded: string[];
let comments: DocComment[];
let logError: string | null;
let available: boolean;
let refuse: boolean;
let api: FakeApi;
let cleanup: (() => void) | undefined;

const DOC = "# A\n\nThe cat sat.\n\nThe dog lay.\n";

function start(path = `/TCK/docs/${PATH}`): HTMLElement {
  navigate(path);
  const mounted = mountInto(App, {});
  cleanup = mounted.destroy;
  return mounted.target;
}

const hash = (path: string): string => files[path]!.hash ?? `h:${files[path]!.text}`;
const sent = (method: string) =>
  api.calls.filter((call) => call.method === method && call.path.startsWith("/api/docs")).map((call) => JSON.parse(call.body ?? "null"));

beforeEach(() => {
  resetQueries();
  localStorage.clear();
  files = { [PATH]: { text: DOC }, "docs/b.md": { text: "# B\n" }, "seeds/x.md": { text: "# Seed\n" } };
  excluded = ["seeds/x.md"];
  comments = [];
  logError = null;
  available = true;
  refuse = false;
  api = fakeApi({}, (url, init) => {
    const { pathname } = url;
    if (!pathname.startsWith("/api/docs")) return null;
    const path = url.searchParams.get("path") ?? "";
    const own = () => comments.filter((row) => row.path === path && !row.deleted_at);
    const broken = logError === null ? {} : { comments_error: logError };
    if (pathname === "/api/docs") {
      const counts: Record<string, number> = {};
      for (const row of comments) if (row.status === "open") counts[row.path] = (counts[row.path] ?? 0) + 1;
      const list: DocEntry[] = Object.keys(files).map((each) => ({
        path: each,
        title: null,
        size: 10,
        stamp: hash(each),
        excluded: excluded.includes(each),
      }));
      const shown = { task_dir: "docs/tasks", comments: logError === null ? counts : {}, ...broken };
      return ok(available ? { available, files: list, ...shown } : { available, reason: "git failed", files: [], ...shown });
    }
    if (pathname === "/api/docs/file") {
      const file = files[path];
      if (!file) return envelopeError(404, "not-found", "no such file");
      return ok({
        path,
        title: null,
        kind: "markdown",
        mime: "text/markdown",
        size: file.large ? 2_000_000 : 10,
        stamp: hash(path),
        hash: hash(path),
        ...(file.large ? {} : { content: file.text }),
        comments: logError === null ? own() : [],
        ...broken,
      });
    }
    if (pathname === "/api/docs/raw") return new Response("text");
    const body = init?.body ? JSON.parse(String(init.body)) : {};
    if (pathname === "/api/docs/comments") {
      if (init?.method === "POST") {
        if (refuse) return envelopeError(409, "conflict", "changed", { reason: "document_changed" });
        const row = comment({ ...body, id: "c-new" });
        comments = [...comments, row];
        return ok(row);
      }
      if (logError !== null) return envelopeError(409, "conflict", logError);
      return ok({ rows: own(), total: own().length, shown: own().length });
    }
    const id = pathname.split("/").at(-1);
    const row = comments.find((each) => each.id === id)!;
    if (init?.method === "DELETE") {
      comments = comments.filter((each) => each !== row);
      return ok({ ...row, deleted_at: "2026-08-25T10:00:00Z" });
    }
    const next = { ...row, ...body };
    comments = comments.map((each) => (each === row ? next : each));
    return ok(next);
  });
});

afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  router.setLeaveGuard(null);
});

const shown = async (target: HTMLElement, text = "The cat sat."): Promise<void> =>
  until(() => expect(target.querySelector(".cdoc-host")?.textContent).toContain(text));

describe("comments on the Docs pages", () => {
  it("select, write, save: the hash it was selected in goes along; then it shows", async () => {
    const target = start();
    await shown(target);
    expect(at(target, "docs-comments")).toBeNull();
    await compose(target, "cat");
    save(target).click();
    await until(() => expect(at(target, "comment-composer")).toBeNull());
    expect(sent("POST")).toEqual([{ path: PATH, hash: `h:${DOC}`, from: "L3-C5", to: "L3-C8", text: "why?" }]);
    await until(() => expect(target.querySelector("mark")?.textContent).toContain("cat"));
    expect(at(target, "threads-count")?.textContent?.trim()).toBe("1 thread");
    // …and in the tree.
    await until(() => expect(at(target, "docs-count-open")?.textContent).toBe("1"));
    expect(at(target, "docs-count-open")!.title).toBe("1 open comment");
  });

  it("edit, resolve, reopen, remove, as on a ticket", async () => {
    comments = [comment()];
    const target = start();
    await until(() => expect(target.querySelector("mark")).not.toBeNull());
    at(target, "threads-count")!.click();
    await until(() => expect(at(target, "comment-thread")).not.toBeNull());
    at(target, "thread-edit")!.click();
    flushSync();
    const area = at(target, "thread-edit-text") as HTMLTextAreaElement;
    area.value = "new words";
    area.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    at(target, "thread-edit-save")!.click();
    await until(() => expect(at(target, "thread-text")?.textContent).toContain("new words"));
    at(target, "thread-close")!.click();
    await until(() => expect(at(target, "thread-reopen")).not.toBeNull());
    expect(target.querySelector("mark")).toBeNull(); // under "Open + resolved" only
    at(target, "thread-reopen")!.click();
    await until(() => expect(at(target, "thread-close")).not.toBeNull());
    at(target, "thread-remove")!.click();
    await until(() => expect(target.querySelector("mark")).toBeNull());
    expect(sent("PATCH")).toEqual([{ text: "new words" }, { status: "closed" }, { status: "open" }]);
    const filter = at(target, "comment-filter") as HTMLSelectElement;
    filter.value = "all";
    filter.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => expect(target.querySelector("mark.removed")).not.toBeNull());
  });

  it("a close from elsewhere shows on the event, with its note", async () => {
    comments = [comment()];
    const target = start();
    await until(() => expect(target.querySelector("mark")).not.toBeNull());
    comments = [comment({ status: "closed", note: "fixed" })];
    void invalidate("/api/docs");
    await until(() => expect(target.querySelector("mark")).toBeNull());
    await until(() => expect(at(target, "docs-count-open")).toBeNull());
    const filter = at(target, "comment-filter") as HTMLSelectElement;
    filter.value = "resolved";
    filter.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => expect(target.querySelector("mark.closed")).not.toBeNull());
  });

  it("a refetch that brings the same keeps the render, and so the selection", async () => {
    comments = [comment()];
    const target = start();
    await until(() => expect(target.querySelector("mark")).not.toBeNull());
    const root = target.querySelector(".md-render");
    select(target, "dog");
    expect(at(target, "comment-action")).not.toBeNull();
    const before = api.calls.length;
    await invalidate("/api/docs");
    flushSync();
    expect(api.calls.length).toBe(before + 2); // the list and the file
    expect(target.querySelector(".md-render")).toBe(root);
    expect(document.getSelection()!.toString()).toBe("dog");
    expect(at(target, "comment-action")).not.toBeNull();
  });

  const change = async (text: string): Promise<void> => {
    files[PATH] = { text };
    refreshDocList("TCK");
  };

  it("a change below the span moves nothing: the save carries the new hash", async () => {
    const target = start();
    await shown(target);
    await compose(target, "cat");
    const text = DOC.replace("dog", "horse");
    await change(text);
    await shown(target, "horse");
    expect(at(target, "comment-composer-outdated")).toBeNull();
    save(target).click();
    await until(() => expect(sent("POST")).toHaveLength(1));
    expect(sent("POST")[0]).toMatchObject({ hash: `h:${text}`, from: "L3-C5", to: "L3-C8" });
  });

  it("a change before it asks for the place again; what was written is kept", async () => {
    const target = start();
    await shown(target);
    await compose(target, "cat");
    const text = `# A\n\nThe cat came.\n\n${DOC.slice(5)}`;
    await change(text);
    await shown(target, "came");
    await until(() => expect(at(target, "comment-composer-outdated")).not.toBeNull());
    expect(save(target).disabled).toBe(true);
    expect(draft(target)).toBe("why?");
    select(target, "sat");
    at(target, "comment-action")!.click();
    flushSync();
    expect(at(target, "comment-composer-outdated")).toBeNull();
    expect(draft(target)).toBe("why?");
    save(target).click();
    await until(() => expect(sent("POST")).toHaveLength(1));
    expect(sent("POST")[0]).toEqual({ path: PATH, hash: `h:${text}`, from: "L5-C9", to: "L5-C12", text: "why?" });
  });

  it("a refused save keeps the draft, and the new text comes", async () => {
    const target = start();
    await shown(target);
    await compose(target, "cat");
    refuse = true;
    files[PATH] = { text: DOC.replace("cat", "cow") };
    save(target).click();
    await until(() => expect(at(target, "comment-composer-outdated")).not.toBeNull());
    await shown(target, "cow");
    expect(at(target, "comment-composer-outdated")).not.toBeNull();
    expect(draft(target)).toBe("why?");
    expect(at(target, "docs-toast")).toBeNull();
  });

  it("another failure is a toast, and keeps the draft", async () => {
    const target = start();
    await shown(target);
    await compose(target, "cat");
    const fetchNow = globalThis.fetch;
    vi.stubGlobal("fetch", (input: RequestInfo | URL, init?: RequestInit) =>
      init?.method === "POST" ? Promise.resolve(envelopeError(500, "io", "disk full")) : fetchNow(input, init),
    );
    save(target).click();
    await until(() => expect(at(target, "docs-toast")?.textContent).toBe("comment failed: disk full"));
    expect(draft(target)).toBe("why?");
    expect(save(target).disabled).toBe(false);
  });

  it("the document deleted under a draft stays until the draft is gone", async () => {
    const target = start();
    await shown(target);
    await compose(target, "cat");
    delete files[PATH];
    refreshDocList("TCK");
    await until(() => expect(api.calls.some((call) => call.path === "/api/docs/comments")).toBe(true));
    await new Promise((done) => setTimeout(done, 20));
    flushSync();
    expect(draft(target)).toBe("why?");
    expect(target.querySelector(".cdoc-host")!.textContent).toContain("The cat sat.");
    at(target, "comment-composer-cancel")!.click();
    await until(() => expect(at(target, "docs-missing")).not.toBeNull());
  });

  it("nor does git failing, or the log, take a draft away", async () => {
    const target = start();
    await shown(target);
    await compose(target, "cat");
    available = false;
    logError = "docs/tasks/_docs/comments.jsonl: line 2 is not valid";
    void invalidate("/api/docs");
    await until(() => expect(at(target, "docs-comments-error")).not.toBeNull());
    expect(draft(target)).toBe("why?");
    at(target, "comment-composer-cancel")!.click();
    await until(() => expect(at(target, "docs-unavailable")).not.toBeNull());
  });

  it("leaving with a draft asks; a place in the same document does not", async () => {
    const target = start();
    await shown(target);
    const unload = (): boolean => window.dispatchEvent(new Event("beforeunload", { cancelable: true }));
    await compose(target, "cat", "cat", "");
    router.go("/TCK/docs/docs/b.md"); // nothing written yet
    expect(router.leaving).toBeNull();
    await shown(target, "B");
    router.go(`/TCK/docs/${PATH}`);
    await shown(target);
    await compose(target, "cat");
    expect(unload()).toBe(false);
    router.go(`/TCK/docs/${PATH}#a`);
    expect(router.leaving).toBeNull();
    expect(draft(target)).toBe("why?");
    for (const path of ["/TCK/docs/docs/b.md", "/TCK/board", "/"]) {
      router.go(path);
      expect(router.leaving?.question).toBe("This comment is not saved — leave and lose it?");
      router.answer(false);
    }
    expect(draft(target)).toBe("why?");
    router.go("/TCK/docs/docs/b.md");
    router.answer(true);
    await shown(target, "B");
    expect(unload()).toBe(true);
    router.go("/TCK/board");
    expect(router.leaving).toBeNull();
  });

  it("an unreadable log: the document, why there are no comments, and none to write", async () => {
    comments = [comment()];
    logError = "docs/tasks/_docs/comments.jsonl: line 2 is not valid";
    const target = start();
    await shown(target);
    expect(at(target, "docs-comments-error")!.textContent).toContain(logError);
    expect(target.querySelector("mark")).toBeNull();
    select(target, "cat");
    expect(at(target, "comment-action")).toBeNull();
    logError = null;
    void invalidate("/api/docs");
    await until(() => expect(target.querySelector("mark")).not.toBeNull());
    expect(at(target, "docs-comments-error")).toBeNull();
  });

  it("a missing file: its comments, to read, resolve and remove; then nothing", async () => {
    delete files[PATH];
    comments = [
      comment({ file_missing: true }),
      comment({ id: "c-2", from: "L1-C1", to: "L1-C2", src_text: "A", file_missing: true, status: "closed", note: "fixed" }),
    ];
    const target = start();
    await until(() => expect(at(target, "comment-row")).not.toBeNull());
    expect(at(target, "docs-missing")).not.toBeNull();
    expect(at(target, "threads-count")).toBeNull();
    expect(target.querySelectorAll("[data-testid='comment-row']")).toHaveLength(1);
    expect(at(target, "comment-row")!.textContent).toContain("file missing");
    const filter = at(target, "comment-filter") as HTMLSelectElement;
    filter.value = "resolved";
    filter.dispatchEvent(new Event("change", { bubbles: true }));
    flushSync();
    expect(at(target, "comment-note")?.textContent).toBe("Note fixed");
    target.querySelector<HTMLElement>('[data-comment-id="c-1"] [data-testid="comment-row-open"]')!.click();
    await until(() => expect(at(target, "thread-file-missing")).not.toBeNull());
    at(target, "thread-remove")!.click();
    await until(() => expect(comments.map((row) => row.id)).toEqual(["c-2"]));
    // The file comes back: the same comments, in its text.
    files[PATH] = { text: DOC };
    refreshDocList("TCK");
    await shown(target);
    expect(target.querySelector("mark.closed, .cmt-marker.closed")).not.toBeNull();
    expect(at(target, "docs-missing")).toBeNull();
  });

  it("one too large to show: its comments above the viewer, no selection", async () => {
    files[PATH] = { large: true, hash: "big" };
    comments = [comment({ drifted: true })];
    const target = start();
    await until(() => expect(at(target, "comment-row")?.textContent).toContain("drifted"));
    expect(at(target, "docs-file-bar")!.textContent).toContain("Too large");
    at(target, "comment-row-open")!.click();
    await until(() => expect(at(target, "comment-thread")).not.toBeNull());
  });

  it("one with too many table cells: its source, which can be commented on", async () => {
    const text = `# Big\n\n${"| a | b |\n".repeat(3000)}`;
    expect(tooManyCells(text)).toBe(true);
    files[PATH] = { text, hash: "big" };
    const target = start();
    await shown(target, "# Big");
    expect(at(target, "docs-file-bar")!.textContent).toContain("Too many table cells");
    await compose(target, "Big");
    save(target).click();
    await until(() => expect(sent("POST")).toHaveLength(1));
    expect(sent("POST")[0]).toMatchObject({ from: "L1-C3", to: "L1-C6", hash: "big" });
  });

  it("the tree: a count per document, folded folders' sums, what is not in the tree", async () => {
    comments = [
      comment(),
      comment({ id: "c-2" }),
      comment({ id: "c-3", path: "docs/b.md" }),
      comment({ id: "c-4", path: "docs/b.md", status: "closed" }),
      comment({ id: "c-5", path: "seeds/x.md" }),
      comment({ id: "c-6", path: "old/gone.md" }),
    ];
    const target = start("/TCK/docs");
    const count = (path: string): string | undefined =>
      target.querySelector(`[data-testid="docs-tree"] [data-path="${path}"] [data-testid="docs-count-open"]`)?.textContent ?? undefined;
    await until(() => expect(count("docs")).toBe("3"));
    const others = [...at(target, "docs-others")!.querySelectorAll<HTMLAnchorElement>("a")];
    expect(others.map((a) => [a.dataset.path, a.textContent?.includes("missing"), a.getAttribute("href")])).toEqual([
      ["old/gone.md", true, "/TCK/docs/old/gone.md"],
      ["seeds/x.md", false, "/TCK/docs/seeds/x.md"],
    ]);
    target.querySelector<HTMLElement>('[data-path="docs"][aria-expanded]')!.click();
    flushSync();
    expect([count("docs"), count(PATH), count("docs/b.md")]).toEqual([undefined, "2", "1"]);
    const input = at(target, "docs-filter") as HTMLInputElement;
    input.value = "a.md";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(count(PATH)).toBe("2");
  });

  it("folderCounts and othersCommented", () => {
    const list = ["a.md", "d/b.md", "d/e/c.md"].map((path) => ({ path, title: null, size: 1, stamp: "1", excluded: path === "a.md" }));
    expect([...folderCounts(list, { "d/b.md": 1, "d/e/c.md": 2, "d/gone.md": 4 })]).toEqual([
      ["d", 3],
      ["d/e", 2],
    ]);
    expect(othersCommented(list, { "a.md": 1, "d/b.md": 1, "d/gone.md": 4 })).toEqual([
      { path: "a.md", missing: false },
      { path: "d/gone.md", missing: true },
    ]);
  });
});
