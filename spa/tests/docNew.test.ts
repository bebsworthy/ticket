// Creating a project document (TCK-xrwq) over jsdom: the path that folder and
// name make, and the page around the document editor. The server's half is
// crates/ticket/tests/{engine,server/api}/doc_create.rs, the whole
// flow in a browser e2e/doc-new.spec.ts.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import { canonicalizeDocument } from "../src/lib/markdown/anchor.ts";
import { docTree, nearestFolder } from "../src/lib/projectDocs.ts";
import { loadDraft, persistDraft } from "../src/lib/editor.svelte.ts";
import { newDocPath, newDocRefusal, newFolders } from "../src/lib/newDoc.ts";
import { buildPaletteCommands } from "../src/lib/paletteCommands.svelte.ts";
import { refreshDocList } from "../src/lib/projectDocs.svelte.ts";
import { router } from "../src/lib/router.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, type FakeApi } from "./helpers.ts";

describe("the path", () => {
  const folders = new Set(["docs", "docs/adr", "café"]);

  it("a name gets its ending; a folder no slashes around it", () => {
    expect(newDocPath("", "plan", folders)).toBe("plan.md");
    expect(newDocPath(" /docs/ ", " plan ", folders)).toBe("docs/plan.md");
    expect(newDocPath("docs", "a/b.MARKDOWN", folders)).toBe("docs/a/b.MARKDOWN");
    expect(newDocPath("docs", "notes.txt", folders)).toBe("docs/notes.txt.md");
    expect(newDocPath("docs", "v1.2", folders)).toBe("docs/v1.2.md");
    expect(newDocPath("docs", "  ", folders)).toBe("");
    // As git lists a new name, and as it listed the folder.
    expect(newDocPath("nöte", "é", folders)).toBe("nöte/é.md");
    expect(newDocPath("café", "x", folders)).toBe("café/x.md");
  });

  it("the folders it would make", () => {
    expect(newFolders("docs/adr/x.md", folders)).toEqual([]);
    expect(newFolders("docs/new/a/x.md", folders)).toEqual(["docs/new", "docs/new/a"]);
  });

  it("what speaks against one", () => {
    const at = { documents: new Set(["docs/SPEC.md"]), taskDir: "docs/tasks" };
    const why = (path: string): string | null => newDocRefusal(path, at);
    for (const path of ["x.md", "docs/new/x.md", ".claude/skills/x/SKILL.md", "CLAUDE.md", "docs/tasks.md", "docs/spec.md", ".notes.md"]) {
      expect(why(path), path).toBeNull();
    }
    for (const path of ["../x.md", "docs/./x.md", "docs//x.md", "a\\b.md", "docs/..", ""]) expect(why(path), path).toMatch(/not a path inside/);
    for (const path of ["a\tb.md", "\u007f.md"]) expect(why(path), path).toMatch(/control character/);
    expect(why(`${"é".repeat(126)}.md`)).toBeNull();
    for (const path of [`${"é".repeat(127)}.md`, `${"a/".repeat(511)}x.md`]) expect(why(path), path).toMatch(/too long/);
    for (const path of ["docs /x.md", "docs/ x.md"]) expect(why(path), path).toMatch(/space/);
    expect(why("docs./x.md")).toMatch(/dot/);
    for (const path of [".md", "docs/.MARKDOWN"]) expect(why(path), path).toMatch(/no name/);
    for (const path of ["docs/tasks/x.md", "Docs/Tasks/a/x.md", ".Ticket/x.md", "a/.GIT/x.md"]) expect(why(path), path).toMatch(/tickets' folder/);
    expect(why("docs/SPEC.md")).toMatch(/There is a document/);
  });

  it("nearestFolder: what the tree has", () => {
    const row = (path: string) => ({ path, title: null, size: 1, stamp: "1", excluded: false });
    const tree = docTree([row("docs/adr/1.md")]);
    expect(nearestFolder(tree, "docs/adr")).toBe("docs/adr");
    expect(nearestFolder(tree, "docs/adr/1.md")).toBe("docs/adr");
    expect(nearestFolder(tree, "docs/gone/x/y.md")).toBe("docs");
    expect(nearestFolder(tree, "seeds/x.md")).toBe("");
  });
});

// --- the page -----------------------------------------------------------------------

let files: Record<string, string>;
let excluded: string[];
/** The answer to the next create. */
let refuse: (() => Response) | null;
/** Keeps a create waiting until it is called. */
let release: (() => void) | null;
let wait: boolean;
let api: FakeApi;
let cleanup: (() => void) | undefined;

const hash = (path: string): string => `h:${files[path]}`;
const posts = () => api.calls.filter((call) => call.method === "POST").map((call) => JSON.parse(call.body ?? "null"));

function describeFile(path: string): Response {
  const text = files[path];
  if (text === undefined) return envelopeError(404, "not-found", "no such file");
  const base = { path, title: null, kind: "markdown", mime: "text/markdown", size: 10 };
  return ok({ ...base, stamp: hash(path), hash: hash(path), content: text, comments: [] });
}

function create(body: string): Response {
  if (refuse) return refuse();
  const { path, content } = JSON.parse(body);
  if (files[path] !== undefined) {
    return envelopeError(409, "conflict", `${path} exists already`, { reason: "document_exists", path });
  }
  files[path] = canonicalizeDocument(content);
  return describeFile(path);
}

beforeEach(() => {
  resetQueries();
  localStorage.clear();
  files = { "README.md": "# Read me\n", "docs/a.md": "# A\n", "docs/adr/1.md": "# One\n", "seeds/x.md": "# Seed\n" };
  excluded = ["seeds/x.md"];
  refuse = null;
  release = null;
  wait = false;
  api = fakeApi({}, (url, init) => {
    const { pathname } = url;
    if (pathname === "/api/docs") {
      const rows = Object.keys(files).map((path) => ({
        path, title: null, size: 10, stamp: hash(path), excluded: excluded.includes(path),
      }));
      return ok({ available: true, task_dir: "docs/tasks", files: rows, comments: {} });
    }
    if (pathname === "/api/docs/comments") return ok({ rows: [], total: 0, shown: 0 });
    if (pathname !== "/api/docs/file") return null;
    if (init?.method !== "POST") return describeFile(url.searchParams.get("path") ?? "");
    const body = String(init.body);
    if (!wait) return create(body);
    return new Promise<void>((resolve) => (release = resolve)).then(() => create(body));
  });
});

afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  router.setLeaveGuard(null);
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

let target: HTMLElement;
const at = <T extends HTMLElement = HTMLElement>(testid: string): T | null =>
  target.querySelector<T>(`[data-testid="${testid}"]`);
const area = (): HTMLTextAreaElement => at<HTMLTextAreaElement>("editor-source")!;
const nameField = (): HTMLInputElement => at<HTMLInputElement>("docs-new-name")!;
const folderField = (): HTMLInputElement => at<HTMLInputElement>("docs-new-folder")!;
const button = (testid: string): HTMLButtonElement => at<HTMLButtonElement>(testid)!;
const told = (): string => at("docs-new-path")!.textContent!.replace(/\s+/g, " ").trim();
const crumbs = (): string => at("docs-crumbs")!.textContent!.replace(/\s+/g, "");
const toasts = (): string[] => [...target.querySelectorAll('[data-testid="docs-toast"]')].map((el) => el.textContent ?? "");

async function until(predicate: () => void): Promise<void> {
  await vi.waitFor(() => {
    flushSync();
    predicate();
  });
}

async function open(path: string): Promise<void> {
  navigate(`/TCK/docs${path}`);
  const mounted = mountInto(App, {});
  ({ target } = mounted);
  cleanup = mounted.destroy;
  await until(() => expect(at("docs-tree")).not.toBeNull());
}

async function opened(folder = ""): Promise<void> {
  await open(`${folder}?new`);
  await until(() => expect(area()).not.toBeNull());
}

function fill(field: HTMLInputElement | HTMLTextAreaElement, text: string): void {
  field.value = text;
  field.dispatchEvent(new Event("input", { bubbles: true }));
  flushSync();
}

function press(key: string, init: KeyboardEventInit = {}, on: EventTarget = document.body): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  on.dispatchEvent(event);
  flushSync();
  return event;
}

describe("a new document", () => {
  it("folder, name, text, save: its page, in place of the form", async () => {
    await opened("/docs");
    expect(document.activeElement).toBe(nameField());
    expect(folderField().value).toBe("docs");
    expect(crumbs()).toBe("Docs/docs/Newdocument");
    const options = [...target.querySelectorAll("datalist option")].map((one) => (one as HTMLOptionElement).value);
    expect(options).toEqual(["docs", "docs/adr", "seeds"]);
    expect(button("editor-save").disabled).toBe(true);
    press("Enter", {}, nameField());
    expect(document.activeElement).toBe(area());
    fill(area(), "# Plan\n\nText.");
    expect(at("editor-preview")!.textContent).toContain("Text.");
    expect(at("comments-locked")).toBeNull();
    // A text without a name is not saved.
    expect(button("editor-save").disabled).toBe(true);
    expect(button("editor-save").title).toBe("It has no name yet");
    press("s", { metaKey: true });
    expect(document.activeElement).toBe(nameField());
    fill(nameField(), "plan");
    expect(told()).toBe("docs/plan.md");
    fill(folderField(), "docs/new");
    expect(told()).toBe("docs/new/plan.mdnew folder");
    expect(api.calls.some((call) => call.method === "POST")).toBe(false);
    button("editor-save").click();
    await until(() => expect(at("docs-document")?.textContent ?? "").toContain("Text."));
    expect(posts()).toEqual([{ path: "docs/new/plan.md", content: "# Plan\n\nText." }]);
    expect(location.pathname + location.search).toBe("/TCK/docs/docs/new/plan.md");
    expect(at("docs-new")).toBeNull();
    expect(at("docs-editor")).toBeNull();
    expect(toasts()).toEqual(["docs/new/plan.md: created, 3 lines"]);
    expect(router.leaving).toBeNull();
    // The tree has it, and the draft is gone.
    await until(() => expect(at("docs-tree")!.querySelector('[data-path="docs/new/plan.md"]')).not.toBeNull());
    for (const part of ["text", "folder", "name"]) expect(loadDraft("docs.new.TCK", part), part).toBeNull();
    expect(loadDraft("docs.TCK", "docs/new/plan.md")).toBeNull();
    // And is edited as any other.
    button("editor-edit").click();
    await until(() => expect(area().value).toBe("# Plan\n\nText.\n"));
  });

  it("is asked for from the tree, a folder's page and the palette", async () => {
    await open("/docs/adr/1.md");
    expect(at("docs-add")!.getAttribute("href")).toBe("/TCK/docs/docs/adr?new");
    expect(at("docs-new-here")).toBeNull();
    at("docs-add")!.click();
    await until(() => expect(folderField()?.value).toBe("docs/adr"));
    history.back();
    await until(() => expect(at("docs-document")).not.toBeNull());
    cleanup?.();

    await open("/docs");
    expect(at("docs-new-here")!.getAttribute("href")).toBe("/TCK/docs/docs?new");
    at("docs-new-here")!.click();
    await until(() => expect(folderField()?.value).toBe("docs"));
    // Back is a step within the same route.
    history.back();
    await until(() => expect(at("docs-folder")).not.toBeNull());
    history.forward();
    await until(() => expect(folderField()?.value).toBe("docs"));
    cleanup?.();

    // An excluded folder: what is made there would not show.
    await open("/seeds");
    await until(() => expect(at("docs-folder")).not.toBeNull());
    expect(at("docs-new-here")).toBeNull();
    expect(at("docs-add")!.getAttribute("href")).toBe("/TCK/docs?new");
    buildPaletteCommands("TCK", {}).find((command) => command.id === "cmd-new-doc")!.run();
    await until(() => expect(folderField()?.value).toBe(""));
    expect(location.pathname + location.search).toBe("/TCK/docs?new");
    expect(crumbs()).toBe("Docs/Newdocument");
  });

  it("says why a name is refused, and saves nothing then", async () => {
    await opened("/docs");
    fill(area(), "text");
    for (const [folder, name, why] of [
      ["docs", "a", "There is a document with that name."],
      ["docs/tasks", "a", "The tickets' folder, .ticket and .git have no documents."],
      ["../x", "a", "That is not a path inside the project."],
      ["docs", "a .md/b", null],
    ] as const) {
      fill(folderField(), folder);
      fill(nameField(), name);
      if (why === null) {
        expect(nameField().getAttribute("aria-invalid")).toBe("false");
        continue;
      }
      expect(told()).toBe(why);
      expect(nameField().getAttribute("aria-invalid")).toBe("true");
      expect(button("editor-save").disabled).toBe(true);
      press("s", { metaKey: true });
    }
    expect(posts()).toEqual([]);
  });

  it("a save that is refused keeps everything; another name is free", async () => {
    await opened("/docs");
    fill(area(), "mine\n");
    fill(nameField(), "b");
    files["docs/b.md"] = "theirs\n"; // meanwhile
    button("editor-save").click();
    await until(() => expect(told()).toBe("docs/b.md exists already"));
    expect(toasts()).toEqual(["not created — draft kept: docs/b.md exists already"]);
    expect(area().value).toBe("mine\n");
    expect(files["docs/b.md"]).toBe("theirs\n");
    expect(button("editor-save").disabled).toBe(true);
    await until(() => expect(document.activeElement).toBe(nameField()));

    refuse = () => envelopeError(422, "invalid", "docs/c.md cannot be created here: git ignores it");
    fill(nameField(), "c");
    expect(told()).toBe("docs/c.md");
    press("s", { ctrlKey: true });
    await until(() => expect(told()).toBe("docs/c.md cannot be created here: git ignores it"));
    refuse = () => {
      throw new TypeError("offline");
    };
    fill(nameField(), "d");
    press("s", { ctrlKey: true });
    await until(() => expect(told()).toContain("offline"));
    refuse = null;
    fill(nameField(), "e");
    button("editor-save").click();
    await until(() => expect(at("docs-document")?.textContent ?? "").toContain("mine"));
    expect(files["docs/e.md"]).toBe("mine\n");
  });

  it("leaving asks, and the draft comes back with its place", async () => {
    await opened("/docs/adr");
    fill(nameField(), "2");
    at("docs-add")!.click(); // the same page: nothing to ask
    flushSync();
    expect(router.leaving).toBeNull();
    fill(area(), "# Two\n");
    at("docs-add")!.click();
    flushSync();
    expect(router.leaving).toBeNull();
    router.go("/TCK/docs/docs/adr"); // the folder itself is another page
    expect(router.leaving?.question).toBe("This document is not created yet — leave? (kept as a draft)");
    router.answer(false);
    expect(area().value).toBe("# Two\n");
    router.go("/TCK/docs/README.md");
    router.answer(true);
    await until(() => expect(at("docs-document")).not.toBeNull());

    at("docs-add")!.click();
    await until(() => expect(area()?.value).toBe("# Two\n"));
    expect(location.pathname).toBe("/TCK/docs");
    expect([folderField().value, nameField().value]).toEqual(["docs/adr", "2"]);
    expect(at("docs-new-kept")).not.toBeNull();
    button("editor-revert").click();
    flushSync();
    expect(area().value).toBe("");
    expect(at("docs-new-kept")).toBeNull();
    for (const part of ["text", "folder", "name"]) expect(loadDraft("docs.new.TCK", part), part).toBeNull();
    fill(area(), "again");
    expect(at("docs-new-kept")).toBeNull();
  });

  it("Done closes; with text it asks, and drops it", async () => {
    await opened("/docs");
    button("editor-done").click();
    await until(() => expect(at("docs-folder")).not.toBeNull());
    expect(location.pathname + location.search).toBe("/TCK/docs/docs");
    at("docs-new-here")!.click();
    await until(() => expect(area()).not.toBeNull());
    fill(area(), "text");
    button("editor-done").click();
    flushSync();
    expect(router.leaving?.question).toBe("This document is not created yet — leave the editor and lose it?");
    router.answer(true);
    await until(() => expect(at("docs-folder")).not.toBeNull());
    expect(router.leaving).toBeNull();
    expect(loadDraft("docs.new.TCK", "text")).toBeNull();
    expect(posts()).toEqual([]);
  });

  it("what is typed while it is created is an edit of the new document", async () => {
    await opened("/docs");
    fill(nameField(), "b");
    fill(area(), "one\n");
    wait = true;
    button("editor-save").click();
    await until(() => expect(release).not.toBeNull());
    expect(nameField().disabled).toBe(true);
    fill(area(), "one\ntwo\n");
    button("editor-save").click(); // not a second one
    release!();
    await until(() => expect(location.pathname).toBe("/TCK/docs/docs/b.md"));
    await until(() => expect(area()?.value).toBe("one\ntwo\n"));
    expect(posts()).toHaveLength(1);
    expect(files["docs/b.md"]).toBe("one\n");
    expect(at("docs-new")).toBeNull();
    expect(at("external-change")).toBeNull(); // based on what is there
    expect(button("editor-save").disabled).toBe(false);
  });

  it("left while it is created: it stays where one is, without a draft", async () => {
    await opened("/docs");
    fill(nameField(), "b");
    fill(area(), "one\n");
    wait = true;
    button("editor-save").click();
    await until(() => expect(release).not.toBeNull());
    router.go("/TCK/docs/README.md");
    router.answer(true);
    await until(() => expect(at("docs-document")).not.toBeNull());
    release!();
    await until(() => expect(loadDraft("docs.new.TCK", "text")).toBeNull());
    expect(location.pathname).toBe("/TCK/docs/README.md");
    expect(files["docs/b.md"]).toBe("one\n");
  });

  it("a document that comes in meanwhile is told from the list", async () => {
    persistDraft("docs.new.TCK", "text", "mine\n");
    persistDraft("docs.new.TCK", "folder", "docs");
    persistDraft("docs.new.TCK", "name", "a");
    await opened();
    expect(told()).toBe("There is a document with that name.");
    expect(at("external-change")).toBeNull(); // there is no text to save over
    delete files["docs/a.md"];
    refreshDocList("TCK");
    await until(() => expect(api.calls.filter((call) => call.path === "/api/docs").length).toBeGreaterThan(1));
    expect(area().value).toBe("mine\n"); // the list does not disturb it
  });

  it("a link to a place in the preview does not leave the form", async () => {
    await opened("/docs");
    fill(area(), "# Plan\n\n[here](#plan)\n");
    at("editor-preview")!.querySelector<HTMLAnchorElement>("a.md-fragment")!.click();
    flushSync();
    expect(router.leaving).toBeNull();
    expect(location.search + location.hash).toBe("?new#plan");
    expect(area()).not.toBeNull();
  });
});
