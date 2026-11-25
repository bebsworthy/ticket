// Where a project document's links lead (TCK-k59a, lib/docLinks.ts): the
// table of the ticket's spec, row by row.

import { describe, expect, it } from "vitest";
import { docHref, docIndex, ignoredHref, openedFrom, resolveDocImage, resolveDocLink } from "../src/lib/docLinks.ts";
import { docPage } from "../src/lib/docPage.ts";
import { renderDocument } from "../src/lib/markdown/render.ts";
import fixture from "./fixtures/doc-links.json";

const file = (path: string) => ({ path, title: null, size: 1, stamp: "1", excluded: path.startsWith("hidden/") });
const index = docIndex("TCK", {
  task_dir: "docs/tasks",
  files: [
    "README.md",
    "docs/SPEC.md",
    "docs/adr/0001 first.md",
    "docs/100%.md",
    "docs/a#b.md",
    "hidden/x.md",
  ].map(file),
});
const from = (href: string, doc = "docs/SPEC.md") => resolveDocLink(doc, href, index);
const page = (href: string) => ({ kind: "page", href });
const filePage = (href: string) => ({ kind: "page", href, file: true });

describe("resolveDocLink", () => {
  it("leaves what has a scheme or a host alone", () => {
    for (const href of ["https://example.com/a.md", "mailto:a@example.com", "//example.com/x", "HTTP://EXAMPLE.COM"]) {
      expect(from(href)).toEqual({ kind: "external", href });
    }
  });

  it("scrolls to a fragment alone", () => {
    expect(from("#goals")).toEqual({ kind: "fragment", fragment: "goals" });
    expect(from("#")).toEqual({ kind: "fragment", fragment: "" });
    expect(from("?x=1#goals")).toEqual({ kind: "fragment", fragment: "goals" });
  });

  it("opens a document, from its own folder or the root", () => {
    expect(from("../README.md")).toEqual(page("/TCK/docs/README.md"));
    expect(from("/README.md")).toEqual(page("/TCK/docs/README.md"));
    expect(from("./adr/../SPEC.md?plain=1#goals")).toEqual(page("/TCK/docs/docs/SPEC.md#goals"));
    expect(from("adr/0001%20first.md#%C3%A9")).toEqual(page("/TCK/docs/docs/adr/0001%20first.md#%C3%A9"));
    expect(from("docs/SPEC.md", "README.md")).toEqual(page("/TCK/docs/docs/SPEC.md"));
    expect(from("a%23b.md")).toEqual(page("/TCK/docs/docs/a%23b.md"));
    // A malformed escape is the name itself.
    expect(from("100%.md")).toEqual(page("/TCK/docs/docs/100%25.md"));
    // An excluded document opens as well.
    expect(from("/hidden/x.md")).toEqual(page("/TCK/docs/hidden/x.md"));
    expect(from("SPEC.md:12")).toEqual(page("/TCK/docs/docs/SPEC.md"));
  });

  it("opens the ticket whose folder it names", () => {
    expect(from("tasks/TCK-k3v9-Some_Title/spec.md#plan")).toEqual(page("/TCK/t/TCK-k3v9"));
    expect(from("tasks/TCK-mapks-Some_Title/spec.md")).toEqual(page("/TCK/t/TCK-mapks"));
    expect(from("tasks/TCK-0001-X/")).toEqual(page("/TCK/t/TCK-0001"));
    expect(from("docs/tasks/TCK-k3v9-X/assets/a.png", "README.md")).toEqual(page("/TCK/t/TCK-k3v9"));
  });

  it("marks the rest of the tickets' folder as broken", () => {
    for (const href of ["tasks", "tasks/", "tasks/_purged.log", "tasks/README.md", "tasks/ALP-k3v9-X/spec.md", "tasks/TCK-X/a.md"]) {
      expect(from(href).kind, href).toBe("broken");
    }
    // A name that only starts alike is another folder.
    expect(from("tasks-old/x.txt")).toEqual(filePage("/TCK/docs/docs/tasks-old/x.txt"));
  });

  it("opens the page of a folder with documents", () => {
    expect(from("adr/")).toEqual(page("/TCK/docs/docs/adr"));
    expect(from("..")).toEqual(page("/TCK/docs"));
    expect(from("/")).toEqual(page("/TCK/docs"));
    expect(from(".")).toEqual(page("/TCK/docs/docs"));
    expect(from("../hidden")).toEqual(page("/TCK/docs/hidden"));
  });

  it("marks missing markdown and what is outside as broken, and says why", () => {
    expect(from("nope.md")).toEqual({ kind: "broken", why: "docs/nope.md: not found" });
    expect(from("nope.MARKDOWN:3")).toEqual({ kind: "broken", why: "docs/nope.MARKDOWN: not found" });
    expect(from("../../x.md")).toEqual({ kind: "broken", why: "../../x.md: outside the project" });
    expect(from("%2e%2e/%2e%2e/etc/passwd").kind).toBe("broken");
    expect(from("/../x").kind).toBe("broken");
    // Names are case-sensitive, as on the server.
    expect(from("spec.md").kind).toBe("broken");
  });

  it("opens the page of any other file, without its line", () => {
    expect(from("../src/main.rs")).toEqual(filePage("/TCK/docs/src/main.rs"));
    for (const href of ["../src/main.rs:12", "../src/main.rs:12-20", "../src/main.rs#L12", "../src/main.rs:12:5"]) {
      expect(from(href), href).toEqual(filePage("/TCK/docs/src/main.rs"));
    }
    // Looks like a scheme and is a line.
    expect(from("build.rs:7")).toEqual(filePage("/TCK/docs/docs/build.rs"));
    expect(from("localhost:8080").kind).toBe("external");
    expect(from("../LICENSE")).toEqual(filePage("/TCK/docs/LICENSE"));
  });
});

// TCK-tgxb: the server says which files git ignores the document opens.
describe("ignored files a document opens", () => {
  const ignored = new Set(["docs/notes.md", "shots/a b.png", "docs/x.log", "docs/odd:1"]);
  const open = (href: string) => resolveDocLink("docs/SPEC.md", href, index, ignored);

  it("opens them from the document, markdown too", () => {
    const href = (path: string) => filePage(`/TCK/docs/${path}?from=docs%2FSPEC.md`);
    expect(open("notes.md#part")).toEqual(href("docs/notes.md"));
    expect(open("/shots/a%20b.png")).toEqual(href("shots/a%20b.png"));
    expect(open("x.log:12")).toEqual(href("docs/x.log"));
    expect(open("odd:1")).toEqual({ kind: "external", href: "odd:1" });
    expect(open("./odd:1")).toEqual(href("docs/odd%3A1"));
  });

  it("leaves every other link as it is", () => {
    expect(open("gone.md")).toEqual({ kind: "broken", why: "docs/gone.md: not found" });
    expect(open("../README.md")).toEqual(page("/TCK/docs/README.md"));
    expect(open("../src/main.rs")).toEqual(filePage("/TCK/docs/src/main.rs"));
    expect(resolveDocLink("docs/SPEC.md", "notes.md", index).kind).toBe("broken");
  });

  it("serves their images from the document, the others without", () => {
    const { resolveImage } = docPage("TCK", "docs/SPEC.md", index, ignored);
    expect(resolveImage("/shots/a%20b.png")).toBe("/api/projects/TCK/docs/raw?path=shots%2Fa+b.png&from=docs%2FSPEC.md");
    expect(resolveImage("/logo.svg")).toBe("/api/projects/TCK/docs/raw?path=logo.svg");
    expect(resolveImage("../../x.png")).toBeNull();
  });

  it("keeps the document in the address", () => {
    const href = ignoredHref("TCK", "a b.log", "docs/é & #1+.md");
    expect(href.startsWith("/TCK/docs/a%20b.log?from=")).toBe(true);
    expect(openedFrom(new URL(href, "http://x").search)).toBe("docs/é & #1+.md");
    expect(openedFrom("?new")).toBeUndefined();
  });

  // The Rust twin (doc_links.rs) reads the same rows: what counts as a link,
  // and where it leads.
  it.each(fixture as { doc: string; source: string; paths: string[] }[])("$doc: $source", ({ doc, source, paths }) => {
    const asked = new Set<string>();
    const none = new Set<string>();
    const spy = { has: (path: string) => (asked.add(path), false) } as unknown as ReadonlySet<string>;
    const empty = { code: "TCK", taskDir: "none", documents: none, folders: none };
    renderDocument(source, document, { page: docPage("TCK", doc, empty, spy) });
    expect([...asked].filter((path) => path !== "").sort()).toEqual([...paths].sort());
  });
});

describe("the rest", () => {
  it("resolves images the same way", () => {
    expect(resolveDocImage("docs/SPEC.md", "img/a%20b.png?raw=1")).toBe("docs/img/a b.png");
    expect(resolveDocImage("docs/SPEC.md", "/logo.svg")).toBe("logo.svg");
    expect(resolveDocImage("docs/SPEC.md", "../../x.png")).toBeNull();
    expect(resolveDocImage("docs/SPEC.md", "#x")).toBeNull();
    expect(resolveDocImage("docs/SPEC.md", "mailto:x.png")).toBeNull();
    expect(resolveDocImage("docs/SPEC.md", "//%zz/x.png")).toBeNull();
  });

  it("writes a page's URL", () => {
    expect(docHref("TCK", "")).toBe("/TCK/docs");
    expect(docHref("TCK", "a b/c#d?.md", "x")).toBe("/TCK/docs/a%20b/c%23d%3F.md#x");
  });
});
