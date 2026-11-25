// The Docs pages (TCK-k59a) over jsdom: the tree and its filter, the page a
// path opens, and what a refetched list changes. Layout, scrolling and real
// files are e2e/docs.spec.ts's.

import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../src/App.svelte";
import type { DocEntry, DocFile } from "../src/api/projectDocs.ts";
import { refreshDocList } from "../src/lib/projectDocs.svelte.ts";
import { docTree, folderAt, foldersOf, frontPage, marked, matchDocs, tooManyCells } from "../src/lib/projectDocs.ts";
import { router } from "../src/lib/router.svelte.ts";
import { resetQueries } from "../src/state/queries.svelte.ts";
import { envelopeError, fakeApi, mountInto, navigate, ok, type FakeApi } from "./helpers.ts";

const entry = (path: string, title: string | null = null, extra: Partial<DocEntry> = {}): DocEntry => ({
  path,
  title,
  size: 10,
  stamp: "1",
  excluded: false,
  ...extra,
});

describe("the lists", () => {
  const files = ["z.md", "docs/b.md", "docs/adr/0010.md", "docs/adr/0002.md", "Docs2/x.md", "a.md"].map((path) => entry(path));

  it("docTree: folders first, by name, numbers as numbers", () => {
    const root = docTree(files);
    expect(root.folders.map((folder) => folder.path)).toEqual(["docs", "Docs2"]);
    expect(root.files.map((file) => file.path)).toEqual(["a.md", "z.md"]);
    expect(folderAt(root, "docs/adr")?.files.map((file) => file.path)).toEqual(["docs/adr/0002.md", "docs/adr/0010.md"]);
    expect(folderAt(root, "")).toBe(root);
    for (const path of ["docs/ad", "docs/adr/0002.md", "nope", "docs/adr/x/y"]) expect(folderAt(root, path), path).toBeNull();
    expect(foldersOf("docs/adr/0002.md")).toEqual(["docs", "docs/adr"]);
    expect(foldersOf("a.md")).toEqual([]);
  });

  it("frontPage: README before index, in any case", () => {
    expect(frontPage([entry("d/index.md"), entry("d/Readme.md")])?.path).toBe("d/Readme.md");
    expect(frontPage([entry("d/index.md"), entry("d/a.md")])?.path).toBe("d/index.md");
    expect(frontPage([entry("d/a.md")])).toBeNull();
  });

  it("matchDocs: title and file name before the rest of the path", () => {
    const list = [entry("spec/a.md", "First"), entry("b/spec.md"), entry("c.md", "The Spec")];
    expect(matchDocs(list, " SPEC ").map((file) => file.path)).toEqual(["b/spec.md", "c.md", "spec/a.md"]);
    expect(matchDocs(list, "  ")).toEqual([]);
  });

  it("tooManyCells: only tables count", () => {
    expect(tooManyCells("| a | b |\n".repeat(2500))).toBe(false);
    expect(tooManyCells("| a | b |\n".repeat(3000))).toBe(true);
    expect(tooManyCells("a | b | c | d\n".repeat(6000))).toBe(false);
  });

  it("marked: every second piece is a match", () => {
    expect(marked("Embedding the embed", "embed")).toEqual(["", "Embed", "ding the ", "embed", ""]);
    expect(marked("İx", "x")).toEqual(["İx"]);
    expect(marked("abc", "")).toEqual(["abc"]);
  });
});

// --- the pages ------------------------------------------------------------------------

let files: DocEntry[];
let contents: Record<string, string>;
let extras: Record<string, Partial<DocFile>>;
let available: boolean;
let api: FakeApi;
let cleanup: (() => void) | undefined;

function start(path: string): HTMLElement {
  navigate(path);
  const mounted = mountInto(App, {});
  cleanup = mounted.destroy;
  return mounted.target;
}

async function until(predicate: () => void): Promise<void> {
  await vi.waitFor(() => {
    flushSync();
    predicate();
  });
}

const at = (target: ParentNode, testid: string): HTMLElement | null =>
  target.querySelector<HTMLElement>(`[data-testid="${testid}"]`);
const rows = (target: ParentNode): string[] =>
  [...target.querySelectorAll<HTMLElement>('[data-testid="docs-tree"] [data-path]')].map((el) => el.dataset.path!);
const asked = (path: string): number => api.calls.filter((call) => call.path + call.search === path).length;

beforeEach(() => {
  resetQueries();
  localStorage.clear();
  available = true;
  files = [
    entry("README.md", "The project"),
    entry("docs/SPEC.md", "Specification"),
    entry("docs/adr/0001.md", "ADR 1"),
    entry("seeds/x.md", "Seed", { excluded: true }),
  ];
  extras = {};
  contents = {
    "README.md": "# The project\n\n[spec](docs/SPEC.md#goals) [adr](docs/adr) [code](src/a.rs) [gone](gone.md)\n",
    "docs/SPEC.md": "# Specification\n\n## Goals\n\ntext\n",
    "docs/adr/0001.md": "# ADR 1\n",
    "seeds/x.md": "# Seed\n",
  };
  api = fakeApi({}, (url) => {
    if (url.pathname === "/api/docs") {
      return ok(
        available
          ? { available, task_dir: "docs/tasks", files }
          : { available, reason: "this project is not in a git repository", task_dir: "docs/tasks", files: [] },
      );
    }
    if (url.pathname === "/api/docs/file") {
      const path = url.searchParams.get("path")!;
      const found = files.find((file) => file.path === path);
      const base = { path, title: null, size: 10, stamp: found?.stamp ?? "1", hash: `h${contents[path]}` };
      const from = url.searchParams.get("from");
      if (path === "local.md" && from === "README.md") {
        return ok({ ...base, kind: "markdown", mime: "text/markdown", linked_from: from });
      }
      if (path === "src/a.rs") return ok({ ...base, kind: "other", mime: "application/octet-stream" });
      const content = contents[path];
      return content === undefined
        ? envelopeError(404, "not-found", "no such file")
        : ok({ ...base, kind: "markdown", mime: "text/markdown", content, ...extras[path] });
    }
    return null;
  });
});

afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe("the Docs pages", () => {
  it("the root: the tree folded, README, and the folder's list", async () => {
    const target = start("/TCK/docs");
    await until(() => expect(target.querySelector(".md-render h1")?.textContent).toBe("The project"));
    expect(at(target, "nav-docs")?.getAttribute("aria-current")).toBe("page");
    expect(rows(target)).toEqual(["docs", "README.md"]);
    expect(at(target, "docs-count")?.textContent).toBe("1 document");
    expect([...at(target, "docs-folder")!.querySelectorAll("a")].map((a) => a.textContent?.trim())).toEqual([
      "The project README.md",
      "docs/ 2 documents",
    ]);
  });

  it("a document: its tree row, its path, its links; a ticket opened from it goes back to it", async () => {
    const target = start("/TCK/docs/README.md");
    await until(() => expect(target.querySelectorAll(".md-render a")).toHaveLength(4));
    const [spec, adr, code, gone] = [...target.querySelectorAll<HTMLAnchorElement>(".md-render a")];
    expect([spec, adr, code].map((a) => a!.getAttribute("href"))).toEqual([
      "/TCK/docs/docs/SPEC.md#goals",
      "/TCK/docs/docs/adr",
      "/TCK/docs/src/a.rs",
    ]);
    expect(gone!.title).toBe("gone.md: not found");
    const tree = at(target, "docs-tree");
    spec!.click();
    await until(() => expect(target.querySelector(".md-render h1")?.textContent).toBe("Specification"));
    expect(location.pathname + location.hash).toBe("/TCK/docs/docs/SPEC.md#goals");
    expect(at(target, "docs-tree")).toBe(tree); // the same tree stays
    expect(rows(target)).toEqual(["docs", "docs/adr", "docs/SPEC.md", "README.md"]);
    expect(tree!.querySelector('[aria-current="page"]')?.textContent?.trim()).toBe("SPEC.md");
    expect(at(target, "docs-crumbs")?.textContent?.replace(/\s+/g, "")).toBe("Docs/docs/SPEC.md");
    router.go("/TCK/t/TCK-0001");
    expect(router.from).toEqual({ section: "docs", url: "/TCK/docs/docs/SPEC.md#goals" });
  });

  it("folders open and stay open", async () => {
    let target = start("/TCK/docs");
    await until(() => expect(rows(target)).toEqual(["docs", "README.md"]));
    target.querySelector<HTMLElement>('[data-path="docs"][aria-expanded]')!.click();
    flushSync();
    expect(rows(target)).toEqual(["docs", "docs/adr", "docs/SPEC.md", "README.md"]);
    cleanup?.();
    target = start("/TCK/docs");
    await until(() => expect(rows(target)).toEqual(["docs", "docs/adr", "docs/SPEC.md", "README.md"]));
  });

  it("the filter is a flat list of titles and paths", async () => {
    const target = start("/TCK/docs");
    await until(() => expect(rows(target)).toHaveLength(2));
    const input = at(target, "docs-filter") as HTMLInputElement;
    const type = (text: string): void => {
      input.value = text;
      input.dispatchEvent(new Event("input", { bubbles: true }));
      flushSync();
    };
    type("adr");
    expect(at(target, "docs-matches")?.textContent?.replace(/\s+/g, " ").trim()).toBe("ADR 1 docs/adr/0001.md");
    expect(at(target, "docs-matches")?.querySelectorAll("mark")).toHaveLength(2);
    type("seed");
    expect(at(target, "docs-no-match")?.textContent).toBe("No document matches.");
    at(target, "docs-filter-clear")!.click();
    flushSync();
    expect(rows(target)).toEqual(["docs", "README.md"]);
  });

  it("a folder's page; an excluded one opens from a link and lists its documents", async () => {
    const target = start("/TCK/docs/docs/adr");
    await until(() => expect(at(target, "docs-folder")?.textContent).toContain("ADR 1"));
    expect(rows(target)).toEqual(["docs", "docs/adr", "docs/adr/0001.md", "docs/SPEC.md", "README.md"]);
    router.go("/TCK/docs/seeds");
    await until(() => expect(at(target, "docs-folder")?.textContent).toContain("Seed"));
    router.go("/TCK/docs/seeds/x.md");
    await until(() => expect(target.querySelector(".md-render h1")?.textContent).toBe("Seed"));
    expect(rows(target)).not.toContain("seeds");
  });

  it("another file: read-only, with a download", async () => {
    const target = start("/TCK/docs/src/a.rs");
    await until(() => expect(at(target, "av-card")).not.toBeNull());
    expect(at(target, "docs-file-bar")?.textContent).toContain("Read-only file, not in the tree");
    expect(at(target, "docs-download")?.getAttribute("href")).toBe("/api/projects/TCK/docs/raw?path=src%2Fa.rs&download=1");
    // No folder page there: no link either.
    expect(at(target, "docs-crumbs")?.querySelectorAll("a")).toHaveLength(1);
  });

  it("an ignored file a document links to: opens from it as a file, with a link back", async () => {
    contents["README.md"] = "# The project\n\n[local](local.md) ![shot](shots/a.png)\n";
    extras["README.md"] = { ignored_links: ["local.md", "shots/a.png"] };
    const target = start("/TCK/docs");
    await until(() => expect(target.querySelectorAll(".md-render a")).toHaveLength(1));
    expect(target.querySelector(".md-render img")?.getAttribute("src")).toBe(
      "/api/projects/TCK/docs/raw?path=shots%2Fa.png&from=README.md",
    );
    const local = target.querySelector<HTMLAnchorElement>(".md-render a")!;
    expect(local.getAttribute("href")).toBe("/TCK/docs/local.md?from=README.md");
    local.click();
    await until(() =>
      expect(at(target, "docs-ignored-note")?.textContent?.trim()).toBe("Git ignores this file; README.md links to it"),
    );
    expect(location.pathname + location.search).toBe("/TCK/docs/local.md?from=README.md");
    expect(at(target, "docs-download")?.getAttribute("href")).toBe(
      "/api/projects/TCK/docs/raw?path=local.md&from=README.md&download=1",
    );
    expect(at(target, "editor-edit")).toBeNull();
    const back = at(target, "docs-ignored-note")!.querySelector("a")!;
    expect(back.getAttribute("href")).toBe("/TCK/docs/README.md");
    back.click();
    await until(() => expect(target.querySelector(".md-render h1")?.textContent).toBe("The project"));

    // The same address without the document, as a step back goes to it.
    router.go("/TCK/docs/local.md?from=README.md");
    await until(() => expect(at(target, "docs-ignored-note")).not.toBeNull());
    history.replaceState(null, "", "/TCK/docs/local.md");
    window.dispatchEvent(new PopStateEvent("popstate"));
    await until(() => expect(at(target, "docs-missing")).not.toBeNull());
  });

  it("a missing document keeps the tree, and comes back", async () => {
    const target = start("/TCK/docs/docs/old.md");
    await until(() => expect(at(target, "docs-missing")).not.toBeNull());
    expect(at(target, "docs-missing")?.textContent).toContain("docs/old.md is not a file git sees in this project.");
    expect(at(target, "docs-tree")).not.toBeNull();
    files = [...files, entry("docs/old.md", "Old", { stamp: "7" })];
    contents["docs/old.md"] = "# Old\n";
    refreshDocList("TCK");
    await until(() => expect(target.querySelector(".md-render h1")?.textContent).toBe("Old"));
  });

  it("a new stamp fetches the document again, and only that", async () => {
    const target = start("/TCK/docs/docs/SPEC.md");
    await until(() => expect(target.querySelector(".md-render h1")?.textContent).toBe("Specification"));
    const before = target.querySelector(".md-render");
    const url = "/api/docs/file?path=docs%2FSPEC.md";
    expect(asked(url)).toBe(1);
    refreshDocList("TCK");
    await until(() => expect(asked("/api/docs")).toBe(2));
    expect(asked(url)).toBe(1);
    expect(target.querySelector(".md-render")).toBe(before);
    files = files.map((file) => (file.path === "docs/SPEC.md" ? { ...file, stamp: "2" } : file));
    contents["docs/SPEC.md"] = "# New title\n";
    refreshDocList("TCK");
    await until(() => expect(target.querySelector(".md-render h1")?.textContent).toBe("New title"));
    expect(asked(url)).toBe(2);
    files = files.filter((file) => file.path !== "docs/SPEC.md");
    delete contents["docs/SPEC.md"];
    refreshDocList("TCK");
    await until(() => expect(at(target, "docs-missing")).not.toBeNull());
  });

  it("the list is fetched again on focus and while the page is visible", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      start("/TCK/docs/README.md");
      await until(() => expect(asked("/api/docs")).toBe(1));
      await vi.advanceTimersByTimeAsync(5000);
      expect(asked("/api/docs")).toBe(2);
      window.dispatchEvent(new Event("focus"));
      await until(() => expect(asked("/api/docs")).toBe(3));
      const hidden = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
      await vi.advanceTimersByTimeAsync(20000);
      expect(asked("/api/docs")).toBe(3);
      hidden.mockRestore();
      cleanup?.();
      cleanup = undefined;
      await vi.advanceTimersByTimeAsync(20000);
      expect(asked("/api/docs")).toBe(3);
    } finally {
      vi.useRealTimers();
    }
  });

  it("says so without git", async () => {
    available = false;
    const target = start("/TCK/docs");
    await until(() => expect(at(target, "docs-unavailable")).not.toBeNull());
    expect(at(target, "docs-unavailable")?.textContent).toContain(
      "Documents are listed from git, and this project is not in a git repository.",
    );
  });
});
