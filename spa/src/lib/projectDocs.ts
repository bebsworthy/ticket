// The project's documents as the Docs pages show them (TCK-k59a): the tree,
// what a filter finds, and a folder's contents. Pure.

import type { DocEntry } from "../api/projectDocs.ts";
import { folderOf, nameOf } from "./docLinks.ts";

export interface DocFolder {
  path: string;
  folders: DocFolder[];
  files: DocEntry[];
}

const byName = (a: string, b: string): number =>
  a.localeCompare(b, "en", { sensitivity: "base", numeric: true }) || (a < b ? -1 : 1);

/** Folders first, then documents, each by name. */
export function docTree(files: readonly DocEntry[]): DocFolder {
  const root: DocFolder = { path: "", folders: [], files: [] };
  const all = new Map<string, DocFolder>([["", root]]);
  const folder = (path: string): DocFolder => {
    let found = all.get(path);
    if (!found) {
      found = { path, folders: [], files: [] };
      all.set(path, found);
      folder(folderOf(path)).folders.push(found);
    }
    return found;
  };
  for (const file of files) folder(folderOf(file.path)).files.push(file);
  for (const { folders, files: own } of all.values()) {
    folders.sort((a, b) => byName(nameOf(a.path), nameOf(b.path)));
    own.sort((a, b) => byName(nameOf(a.path), nameOf(b.path)));
  }
  return root;
}

/** The folder at `path`, or null. */
export function folderAt(root: DocFolder, path: string): DocFolder | null {
  let at: DocFolder | undefined = root;
  if (path === "") return root;
  for (let end = path.indexOf("/"); at; end = path.indexOf("/", end + 1)) {
    const prefix: string = end === -1 ? path : path.slice(0, end);
    at = at.folders.find((child) => child.path === prefix);
    if (end === -1) break;
  }
  return at ?? null;
}

/** The folder nearest to `path` that the tree has: it, or one it is in. */
export function nearestFolder(root: DocFolder, path: string): string {
  let at = path;
  while (folderAt(root, at) === null) at = folderOf(at);
  return at;
}

/** The folders a path is in, outermost first. */
export function foldersOf(path: string): string[] {
  const found: string[] = [];
  for (let at = folderOf(path); at !== ""; at = folderOf(at)) found.unshift(at);
  return found;
}

/** The open comments in each folder, at any depth, of what the tree shows. */
export function folderCounts(files: readonly DocEntry[], counts: Record<string, number>): Map<string, number> {
  const sums = new Map<string, number>();
  for (const { path } of files) {
    const own = counts[path] ?? 0;
    if (own > 0) for (const at of foldersOf(path)) sums.set(at, (sums.get(at) ?? 0) + own);
  }
  return sums;
}

/** What has open comments and is not in the tree: `missing`, or left out. */
export function othersCommented(
  files: readonly DocEntry[],
  counts: Record<string, number>,
): { path: string; missing: boolean }[] {
  const listed = new Map(files.map((file) => [file.path, file]));
  return Object.keys(counts)
    .filter((path) => listed.get(path)?.excluded !== false)
    .sort(byName)
    .map((path) => ({ path, missing: !listed.has(path) }));
}

/** What the folder's page shows above its list. */
export function frontPage(files: readonly DocEntry[]): DocEntry | null {
  const named = (name: string): DocEntry | undefined =>
    files.find((file) => nameOf(file.path).toLowerCase() === name);
  return named("readme.md") ?? named("index.md") ?? null;
}

const TABLE_LINE = /^[ \t]*\|.*$/gm;
const MAX_PIPES = 8_000;

/** Whether rendering would freeze the page: the parser's time grows with the
 * square of a document's table cells (well under a second at this many). */
export function tooManyCells(markdown: string): boolean {
  let pipes = 0;
  for (const [line] of markdown.matchAll(TABLE_LINE)) pipes += line.split("|").length - 1;
  return pipes > MAX_PIPES;
}

/** The documents whose path or title has `text`: title and file name first. */
export function matchDocs(files: readonly DocEntry[], text: string): DocEntry[] {
  const wanted = text.trim().toLowerCase();
  if (wanted === "") return [];
  const near: DocEntry[] = [];
  const far: DocEntry[] = [];
  for (const file of files) {
    const own = `${file.title ?? ""}\n${nameOf(file.path)}`.toLowerCase();
    if (own.includes(wanted)) near.push(file);
    else if (file.path.toLowerCase().includes(wanted)) far.push(file);
  }
  return [...near, ...far];
}

/** `text` in pieces, every second one a match of `wanted`. */
export function marked(text: string, wanted: string): string[] {
  const needle = wanted.trim().toLowerCase();
  const lower = text.toLowerCase();
  // A letter whose lower case is longer would shift the rest: no marks.
  if (needle === "" || lower.length !== text.length) return [text];
  const pieces: string[] = [];
  let from = 0;
  for (let at = lower.indexOf(needle); at !== -1; at = lower.indexOf(needle, from)) {
    pieces.push(text.slice(from, at), text.slice(at, at + needle.length));
    from = at + needle.length;
  }
  return [...pieces, text.slice(from)];
}
