// Where the links of a project document lead (TCK-k59a). Pure: the document
// list is the only thing it knows of the project, so a file that is no
// document is not checked here; its page says when there is none. Of the files
// git ignores it knows those the server opens from this document (TCK-tgxb),
// by the same resolution: `tests/fixtures/doc-links.json` pins it to the Rust
// one (doc_links.rs).

import type { LinkTarget } from "./markdown/render.ts";

/** The list, as links ask it. */
export interface DocIndex {
  code: string;
  taskDir: string;
  documents: ReadonlySet<string>;
  /** Every folder with a document below it, without the root. */
  folders: ReadonlySet<string>;
}

export function docIndex(code: string, list: { task_dir: string; files: readonly { path: string }[] }): DocIndex {
  const documents = new Set<string>();
  const folders = new Set<string>();
  for (const { path } of list.files) {
    documents.add(path);
    for (let at = path.lastIndexOf("/"); at !== -1; at = path.lastIndexOf("/", at - 1)) {
      folders.add(path.slice(0, at));
    }
  }
  return { code, taskDir: list.task_dir, documents, folders };
}

/** The page of a document, folder or file; the root's is the Docs page. */
export function docHref(code: string, path: string, fragment = ""): string {
  const page = [`/${encodeURIComponent(code)}/docs`];
  if (path !== "") page.push(...path.split("/").map(encodeURIComponent));
  return page.join("/") + (fragment === "" ? "" : `#${fragment}`);
}

/** The page of a file git ignores, which opens because the document `from`
 * links to it (TCK-tgxb). */
export function ignoredHref(code: string, path: string, from: string): string {
  return `${docHref(code, path)}?${new URLSearchParams({ from })}`;
}

/** The document the page with the query `search` was opened from. */
export function openedFrom(search: string): string | undefined {
  return new URLSearchParams(search).get("from") ?? undefined;
}

/** The page that makes a document in `folder` (TCK-xrwq). */
export function newDocHref(code: string, folder: string): string {
  return `${docHref(code, folder)}?new`;
}

/** Whether the page with the query `search` makes one. */
export function makesDoc(search: string): boolean {
  return new URLSearchParams(search).has("new");
}

/** The folder of a path; "" is the root. */
export function folderOf(path: string): string {
  return path.slice(0, Math.max(0, path.lastIndexOf("/")));
}

/** The last segment of a path. */
export function nameOf(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

export function isMarkdownPath(path: string): boolean {
  return /\.(?:md|markdown)$/i.test(path);
}

const NONE: ReadonlySet<string> = new Set();

const SCHEME = /^[a-z][a-z0-9+.-]*:/i;
/** `main.rs:12`, `src/main.rs:12-20`: a place in a file, not a scheme. */
const LINE = /:\d+(?:[-:]\d+)?$/;
const FILE_AND_LINE = /^[^/:]*\.[^/:]*:\d+(?:[-:]\d+)?$/;

/** A scheme or a host, outside the project. */
function external(url: string): boolean {
  return url.startsWith("//") || (SCHEME.test(url) && !FILE_AND_LINE.test(url.split(/[?#]/, 1)[0] as string));
}

/** `href` of the document at `docPath`, which opens the `ignored` files. The
 * URL's scheme was checked (`safeUrl`) by the renderer. */
export function resolveDocLink(
  docPath: string,
  href: string,
  index: DocIndex,
  ignored: ReadonlySet<string> = NONE,
): LinkTarget {
  const url = href.trim();
  if (external(url)) return { kind: "external", href: url };
  const hash = url.indexOf("#");
  const fragment = hash === -1 ? "" : url.slice(hash + 1);
  const written = decode((hash === -1 ? url : url.slice(0, hash)).split("?", 1)[0] as string);
  if (written === "") return { kind: "fragment", fragment };
  const path = join(docPath, written);
  if (path === null) return { kind: "broken", why: `${written}: outside the project` };
  return target(docPath, path, fragment, index, ignored);
}

function target(
  docPath: string,
  path: string,
  fragment: string,
  index: DocIndex,
  ignored: ReadonlySet<string>,
): LinkTarget {
  const { code } = index;
  if (index.documents.has(path)) return { kind: "page", href: docHref(code, path, fragment) };
  if (path === index.taskDir || path.startsWith(`${index.taskDir}/`)) {
    const id = ticketOf(path.slice(index.taskDir.length + 1), code);
    if (id !== null) return { kind: "page", href: `/${encodeURIComponent(code)}/t/${encodeURIComponent(id)}` };
    return { kind: "broken", why: `${path}: in the tickets' folder, but not of a ticket` };
  }
  if (path === "" || index.folders.has(path)) return { kind: "page", href: docHref(code, path) };
  const file = path.replace(LINE, "");
  if (file !== path && index.documents.has(file)) return { kind: "page", href: docHref(code, file) };
  for (const at of [path, file]) {
    if (ignored.has(at)) return { kind: "page", href: ignoredHref(code, at, docPath), file: true };
  }
  if (isMarkdownPath(file)) return { kind: "broken", why: `${file}: not found` };
  return { kind: "page", href: docHref(code, file), file: true };
}

/** The ticket whose folder `rest` is in: `<CODE>-<suffix>-<slug>/…`. */
function ticketOf(rest: string, code: string): string | null {
  const [name = ""] = rest.split("/", 1);
  const prefix = `${code.toUpperCase()}-`;
  if (!name.startsWith(prefix)) return null;
  const [, suffix = ""] = /^([0-9a-z]{2,})(?:-|$)/.exec(name.slice(prefix.length)) ?? [];
  return suffix === "" ? null : prefix + suffix;
}

/** The path an image names, for the raw route; null outside the project. */
export function resolveDocImage(docPath: string, src: string): string | null {
  const url = src.trim();
  if (external(url)) return null;
  const written = decode(url.split(/[?#]/, 1)[0] as string);
  return written === "" ? null : join(docPath, written);
}

/** `relative` seen from the document's folder, or from the root with a
 * leading `/`; null above the root. "" is the root itself. */
function join(docPath: string, relative: string): string | null {
  const folder = relative.startsWith("/") ? "" : folderOf(docPath);
  const path: string[] = [];
  for (const segment of `${folder}/${relative}`.split("/")) {
    if (segment === "" || segment === ".") continue;
    if (segment !== "..") path.push(segment);
    else if (path.pop() === undefined) return null;
  }
  return path.join("/");
}

function decode(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}
