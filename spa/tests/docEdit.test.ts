// Editing a project document (TCK-pk5y) over jsdom: the page around the
// ticket editor's pane, which tests/editor.test.ts has. The server's half is
// tests/server/api/doc_edit.rs, the whole flow in a browser
// e2e/doc-edit.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import type { DocComment, DocFile } from "../src/api/projectDocs.ts";
import { loadDraft, persistDraft } from "../src/lib/editor.svelte.ts";
import { refreshDocList } from "../src/lib/projectDocs.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";
import { invalidate, resetQueries } from "../src/state/queries.svelte.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, type FakeApi } from "./helpers.ts";

const PATH = "docs/a.md";
const DOC = "---\nowner: me\n---\n# A\n\nThe cat sat.\n";
const STALE = "This file changed on disk — your draft is untouched; reload to see";

let files: Record<string, string>;
let extra: Partial<DocFile>;
let comments: DocComment[];
/** The answer to the next save. */
let refuse: (() => Response) | null;
/** Keeps a save waiting until it is called. */
let release: (() => void) | null;
let wait: boolean;
let api: FakeApi;
let cleanup: (() => void) | undefined;

const hash = (path: string): string => `h:${files[path]}`;
const puts = () => api.calls.filter((call) => call.method === "PUT").map((call) => JSON.parse(call.body ?? "null"));

function describeFile(path: string): Response {
  const text = files[path];
  if (text === undefined) return envelopeError(404, "not-found", "no such file");
  const own = comments.filter((row) => row.path === path);
  const base = { path, title: null, kind: "markdown", mime: "text/markdown", size: 10 };
  return ok({ ...base, stamp: hash(path), hash: hash(path), content: text, comments: own, ...extra });
}

function save(body: string): Response {
  if (refuse) return refuse();
  const { path, hash: base, content } = JSON.parse(body);
  if (files[path] === undefined) return describeFile(path);
  if (base !== hash(path)) {
    return envelopeError(409, "conflict", "changed", { reason: "document_changed", path, hash: hash(path) });
  }
  files[path] = content;
  return describeFile(path);
}

beforeEach(() => {
  resetQueries();
  localStorage.clear();
  files = { [PATH]: DOC, "docs/b.md": "# B\n", "README.md": "# Read me\n" };
  extra = {};
  comments = [];
  refuse = null;
  release = null;
  wait = false;
  api = fakeApi({}, (url, init) => {
    const { pathname } = url;
    if (!pathname.startsWith("/api/docs")) return null;
    if (pathname === "/api/docs") {
      const rows = Object.keys(files).map((path) => ({ path, title: null, size: 10, stamp: hash(path), excluded: false }));
      return ok({ available: true, task_dir: "docs/tasks", files: rows, comments: {} });
    }
    if (pathname === "/api/docs/comments") return ok({ rows: [], total: 0, shown: 0 });
    if (pathname !== "/api/docs/file") return null;
    if (init?.method !== "PUT") return describeFile(url.searchParams.get("path") ?? "");
    const body = String(init.body);
    if (!wait) return save(body);
    return new Promise<void>((resolve) => (release = resolve)).then(() => save(body));
  });
});

afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  router.setLeaveGuard(null);
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

// --- the page -----------------------------------------------------------------------

let target: HTMLElement;
const at = <T extends HTMLElement = HTMLElement>(testid: string): T | null =>
  target.querySelector<T>(`[data-testid="${testid}"]`);
const area = (): HTMLTextAreaElement => at<HTMLTextAreaElement>("editor-source")!;
const button = (testid: string): HTMLButtonElement => at<HTMLButtonElement>(testid)!;
const toasts = (): string[] => [...target.querySelectorAll('[data-testid="docs-toast"]')].map((el) => el.textContent ?? "");

async function until(predicate: () => void): Promise<void> {
  await vi.waitFor(() => {
    flushSync();
    predicate();
  });
}

async function open(path = PATH): Promise<void> {
  navigate(`/TCK/docs/${path}`);
  const mounted = mountInto(App, {});
  ({ target } = mounted);
  cleanup = mounted.destroy;
  await until(() => expect(target.querySelector('.cdoc-host [id^="doc-"], [data-testid="editor-source"]')).not.toBeNull());
}

async function editing(path = PATH): Promise<void> {
  await open(path);
  button("editor-edit").click();
  await until(() => expect(area()).not.toBeNull());
}

function type(text: string): void {
  area().value = text;
  area().dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

function press(key: string, init: KeyboardEventInit = {}, on: EventTarget = document.body): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  on.dispatchEvent(event);
  flushSync();
  return event;
}

/** The file changes on disk, and the list says so. */
function changeOnDisk(text: string | null): void {
  if (text === null) delete files[PATH];
  else files[PATH] = text;
  refreshDocList("TCK");
}

describe("editing a document", () => {
  it("Edit, type, save: what was loaded goes along; back to the document", async () => {
    await editing();
    expect(area().value).toBe(DOC); // the front matter too
    expect(document.activeElement).toBe(area());
    expect(button("editor-save").disabled).toBe(true);
    expect(at("editor-preview")!.textContent).toContain("The cat sat.");
    type("# A\n\nThe dog sat.\n");
    expect(at("editor-preview")!.textContent).toContain("The dog sat.");
    expect(at("comments-locked")).not.toBeNull();
    button("editor-save").click();
    await until(() => expect(at("docs-document")?.textContent).toContain("The dog sat."));
    expect(puts()).toEqual([{ path: PATH, hash: `h:${DOC}`, content: "# A\n\nThe dog sat.\n" }]);
    expect(at("docs-editor")).toBeNull();
    expect(toasts()).toEqual([`${PATH}: 6 → 3 lines`]);
    expect(loadDraft("docs.TCK", PATH)).toBeNull();
    // The list comes again with the file, without waiting for its turn.
    const list = () => api.calls.filter((call) => call.path === "/api/docs").length;
    await until(() => expect(list()).toBeGreaterThan(1));
  });

  it("`e` starts and ⌘S saves; neither where it does not belong", async () => {
    await open();
    press("e", { metaKey: true });
    expect(at("docs-editor")).toBeNull();
    expect(press("s", { metaKey: true }).defaultPrevented).toBe(false); // nothing is edited
    expect(press("e").defaultPrevented).toBe(true);
    await until(() => expect(area()).not.toBeNull());
    expect(press("s", { metaKey: true }, area()).defaultPrevented).toBe(true);
    expect(puts()).toEqual([]); // nothing to save
    type("new\n");
    press("s", { ctrlKey: true }, area());
    await until(() => expect(puts()).toHaveLength(1));
  });

  it("Done closes; with edits it asks, in the app's own dialog", async () => {
    await editing();
    button("editor-done").click();
    await until(() => expect(at("docs-document")).not.toBeNull());
    button("editor-edit").click();
    await until(() => expect(area()).not.toBeNull());
    type("mine\n");
    button("editor-done").click();
    flushSync();
    expect(router.leaving?.question).toBe("This document has unsaved edits — leave the editor and lose them?");
    router.answer(false);
    flushSync();
    expect(area().value).toBe("mine\n");
    button("editor-revert").click();
    flushSync();
    expect(area().value).toBe(DOC);
    type("mine\n");
    button("editor-done").click();
    router.answer(true);
    await until(() => expect(at("docs-document")?.textContent).toContain("The cat sat."));
    expect(loadDraft("docs.TCK", PATH)).toBeNull();
    expect(puts()).toEqual([]);
  });

  it("a folder's README is not edited in the folder's page, nor a file that cannot be", async () => {
    await open("");
    expect(at("editor-edit")).toBeNull();
    press("e");
    flushSync();
    expect(at("docs-editor")).toBeNull();
    cleanup?.();
    extra = { edit_refused: "it is read-only" };
    await open();
    expect(at("editor-edit")).toBeNull();
    expect(at("docs-edit-refused")!.textContent).toBe("Cannot be edited here: it is read-only");
    press("e");
    flushSync();
    expect(at("docs-editor")).toBeNull();
  });

  it("the preview opens the ignored files the saved document opens, no others", async () => {
    extra = { ignored_links: ["docs/a.png"] };
    await editing();
    type("![a](a.png) ![b](b.png)\n");
    const sources = () => [...at("editor-preview")!.querySelectorAll("img")].map((el) => el.getAttribute("src"));
    await until(() =>
      expect(sources()).toEqual([
        "/api/projects/TCK/docs/raw?path=docs%2Fa.png&from=docs%2Fa.md",
        "/api/projects/TCK/docs/raw?path=docs%2Fb.png",
      ]),
    );
  });

  it("no asset to insert: a document has none", async () => {
    await editing();
    expect(at("editor-asset")).toBeNull();
    const paste = new Event("paste", { bubbles: true, cancelable: true });
    Object.assign(paste, { clipboardData: { files: [new File(["x"], "x.png")], items: [], types: ["Files"] } });
    area().dispatchEvent(paste);
    expect(paste.defaultPrevented).toBe(false);
  });

  it("one with too many table cells has no preview, and keeps its textarea", async () => {
    const row = `|${" a |".repeat(99)}\n`;
    files[PATH] = row.repeat(100);
    navigate(`/TCK/docs/${PATH}`);
    const mounted = mountInto(App, {});
    ({ target } = mounted);
    cleanup = mounted.destroy;
    await until(() => expect(at("editor-edit")).not.toBeNull());
    button("editor-edit").click();
    await until(() => expect(area()).not.toBeNull());
    expect(at("editor-preview")).toBeNull();
    expect(at("editor-no-preview")).not.toBeNull();
    const same = area();
    type("# Short\n");
    await until(() => expect(at("editor-preview")?.textContent).toContain("Short"));
    expect(area()).toBe(same);
  });

  it("a long one is rendered when typing rests", async () => {
    files[PATH] = `# A\n\n${"word ".repeat(10_000)}\n`;
    await editing();
    type(`# B\n\n${"word ".repeat(10_000)}\n`);
    expect(at("editor-preview")!.textContent).toContain("A");
    expect(at("editor-preview")!.querySelector("h1")!.textContent).toBe("A");
    await until(() => expect(at("editor-preview")!.querySelector("h1")!.textContent).toBe("B"));
  });
});

describe("a document that changes while it is edited", () => {
  it("never loses what is typed: the notice, then a save over it", async () => {
    await editing();
    type("mine\n");
    changeOnDisk("theirs\n");
    await until(() => expect(at("external-change")?.textContent).toContain(STALE));
    expect(area().value).toBe("mine\n");
    // The save that follows is the explicit overwrite.
    button("editor-save").click();
    await until(() => expect(at("docs-document")?.textContent).toContain("mine"));
    expect(puts()).toEqual([{ path: PATH, hash: "h:theirs\n", content: "mine\n" }]);
  });

  it("reload sources takes what is there", async () => {
    await editing();
    type("mine\n");
    changeOnDisk("theirs\n");
    await until(() => expect(at("external-change")).not.toBeNull());
    files[PATH] = "theirs, again\n";
    button("editor-reload").click();
    await until(() => expect(area().value).toBe("theirs, again\n"));
    expect(at("external-change")).toBeNull();
    type("theirs and mine\n");
    button("editor-save").click();
    await until(() => expect(puts()).toEqual([{ path: PATH, hash: "h:theirs, again\n", content: "theirs and mine\n" }]));
  });

  it("without edits it is simply the new text", async () => {
    await editing();
    changeOnDisk("theirs\n");
    await until(() => expect(area().value).toBe("theirs\n"));
    expect(at("external-change")).toBeNull();
  });

  it("a save the page did not know to be stale is refused, and the draft kept", async () => {
    await editing();
    type("mine\n");
    files[PATH] = "theirs\n";
    button("editor-save").click();
    await until(() => expect(at("external-change")).not.toBeNull());
    expect(toasts()).toEqual(["changed elsewhere — reload sources, or save again to overwrite"]);
    expect(area().value).toBe("mine\n");
    expect(files[PATH]).toBe("theirs\n");
    button("editor-save").click();
    await until(() => expect(files[PATH]).toBe("mine\n"));
  });

  it("a change of nothing the text shows is none: the save goes on from it", async () => {
    await editing();
    type("mine\n");
    extra = { hash: "h:crlf", stamp: "crlf" };
    void invalidate("/api/docs");
    await until(() => expect(api.calls.filter((call) => call.path.startsWith("/api/docs/file")).length).toBeGreaterThan(1));
    await new Promise((resolve) => setTimeout(resolve, 20));
    flushSync();
    expect(at("external-change")).toBeNull();
    button("editor-save").click();
    await until(() => expect(puts()[0]?.hash).toBe("h:crlf"));
  });

  it("gone: the draft stays until it is given up", async () => {
    await editing();
    type("mine\n");
    changeOnDisk(null);
    await until(() => expect(at("external-change")?.textContent).toContain("your draft is kept"));
    expect(at("editor-reload")).toBeNull();
    button("editor-save").click();
    await until(() => expect(toasts()).toEqual(["save failed — draft kept: no such file"]));
    expect(area().value).toBe("mine\n");
    button("editor-done").click();
    router.answer(true);
    await until(() => expect(at("docs-missing")).not.toBeNull());
  });

  it("gone while nothing was changed: its page says so", async () => {
    await editing();
    changeOnDisk(null);
    await until(() => expect(at("docs-missing")).not.toBeNull());
    expect(at("docs-editor")).toBeNull();
  });

  it("any other failure keeps the draft", async () => {
    await editing();
    type("mine\n");
    refuse = () => envelopeError(422, "invalid", "it would be over 1 MiB");
    button("editor-save").click();
    await until(() => expect(toasts()).toEqual(["save failed — draft kept: it would be over 1 MiB"]));
    expect(area().value).toBe("mine\n");
    expect(at("external-change")).toBeNull();
  });

  it("what is typed while it is being saved is kept, and saved next", async () => {
    await editing();
    type("one\n");
    wait = true;
    button("editor-save").click();
    await until(() => expect(release).not.toBeNull());
    expect(button("editor-save").disabled).toBe(true);
    type("one\ntwo\n");
    wait = false;
    release!();
    await until(() => expect(button("editor-save").textContent).toContain("Save ⌘S"));
    expect(area().value).toBe("one\ntwo\n");
    expect(loadDraft("docs.TCK", PATH)).toBe("one\ntwo\n");
    expect(at("external-change")).toBeNull();
    button("editor-save").click();
    await until(() => expect(puts()[1]).toEqual({ path: PATH, hash: "h:one\n", content: "one\ntwo\n" }));
  });
});

describe("leaving a document being edited", () => {
  it("asks, and keeps the draft for the next time", async () => {
    await editing();
    const unload = (): boolean => window.dispatchEvent(new Event("beforeunload", { cancelable: true }));
    router.go("/TCK/docs/docs/b.md"); // nothing typed
    expect(router.leaving).toBeNull();
    await until(() => expect(at("docs-document")?.dataset.path).toBe("docs/b.md"));
    router.go(`/TCK/docs/${PATH}`);
    await until(() => expect(at("docs-document")?.dataset.path).toBe(PATH));
    button("editor-edit").click();
    await until(() => expect(area()).not.toBeNull());
    type("mine\n");
    expect(unload()).toBe(false);
    router.go(`/TCK/docs/${PATH}#a`);
    expect(router.leaving).toBeNull();
    router.go("/TCK/docs/docs/b.md");
    expect(router.leaving?.question).toBe("This document has unsaved edits — leave? (kept as a draft)");
    router.answer(true);
    await until(() => expect(at("docs-document")?.dataset.path).toBe("docs/b.md"));
    expect(unload()).toBe(true);
    router.go("/TCK/board");
    expect(router.leaving).toBeNull();
    router.go(`/TCK/docs/${PATH}`);
    await until(() => expect(area()?.value).toBe("mine\n"));
    expect(at("external-change")).toBeNull();
    expect(unload()).toBe(false);
  });

  it("asks before another `?from` of the same path, which is another page", async () => {
    await editing();
    type("# Mine\n");
    router.go(`/TCK/docs/${PATH}#x`);
    expect(router.leaving).toBeNull();
    router.go(`/TCK/docs/${PATH}?from=README.md`);
    expect(router.leaving?.question).toBe("This document has unsaved edits — leave? (kept as a draft)");
    router.answer(false);
  });

  it("a draft from before a change is stale when it comes back", async () => {
    persistDraft("docs.TCK", PATH, "mine\n", "# As it was\n");
    await open();
    await until(() => expect(area()?.value).toBe("mine\n"));
    expect(at("external-change")).not.toBeNull();
  });

  it("a draft from before a change of bytes that the text does not show is not", async () => {
    await editing();
    type("mine\n");
    cleanup!();
    resetQueries();
    extra = { hash: "h:with CRLF" };
    await open();
    await until(() => expect(area()?.value).toBe("mine\n"));
    expect(at("external-change")).toBeNull();
    button("editor-save").click();
    await until(() => expect(puts()).toHaveLength(1));
    expect(puts()[0].hash).toBe("h:with CRLF");
  });

  it("a draft of a file that cannot be edited now asks nothing", async () => {
    persistDraft("docs.TCK", PATH, "mine\n", DOC);
    extra = { edit_refused: "it is read-only" };
    await open();
    expect(at("docs-edit-refused")).not.toBeNull();
    router.go("/TCK/docs/docs/b.md");
    expect(router.leaving).toBeNull();
    expect(loadDraft("docs.TCK", PATH)).toBe("mine\n");
  });

  it("Edit asks before it drops a comment being written; the preview takes none", async () => {
    await open();
    const host = target.querySelector(".cdoc-host")!;
    const select = (): void => {
      const within = target.querySelector(".cdoc-host p")!.firstChild!;
      const range = document.createRange();
      range.setStart(within, 4);
      range.setEnd(within, 7);
      document.getSelection()!.removeAllRanges();
      document.getSelection()!.addRange(range);
      document.dispatchEvent(new Event("selectionchange"));
      flushSync();
    };
    expect(host).not.toBeNull();
    select();
    at("comment-action")!.click();
    flushSync();
    const composer = at<HTMLTextAreaElement>("comment-composer-text")!;
    composer.value = "why?";
    composer.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    button("editor-edit").click();
    flushSync();
    expect(router.leaving?.question).toBe("This comment is not saved — leave and lose it?");
    router.answer(false);
    flushSync();
    expect(at("docs-editor")).toBeNull();
    button("editor-edit").click();
    router.answer(true);
    await until(() => expect(area()).not.toBeNull());
    expect(at("comment-composer")).toBeNull();
    select();
    expect(at("comment-action")).toBeNull();
    router.go("/TCK/board");
    expect(router.leaving).toBeNull();
  });
});
