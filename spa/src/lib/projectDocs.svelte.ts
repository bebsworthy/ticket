// The Docs pages' live half (TCK-k59a): the document list, kept fresh while a
// page shows it, and which folders of the tree are open.

import { SvelteSet } from "svelte/reactivity";
import { docsList, type DocList } from "../api/projectDocs.ts";
import { projectKey, refetch, useQuery, type QueryEntry } from "../state/queries.svelte.ts";
import { foldersOf } from "./projectDocs.ts";

const key = (code: string): string => projectKey(code, "/api/docs");

/** The list of `code` (call while a component initialises). */
export function useDocList(code: string): QueryEntry<DocList> {
  return useQuery<DocList>(key(code), () => docsList(code));
}

/** Fetch the list again. */
export function refreshDocList(code: string): void {
  void refetch(key(code));
}

const EVERY_MS = 5000;

/** Keep the list of `code` fresh until the returned function runs: no event
 * tells that a file changed. A hidden tab asks nothing. */
export function watchDocList(code: string, entry: QueryEntry<DocList>): () => void {
  const look = (): void => {
    if (document.visibilityState !== "hidden" && !entry.loading) refreshDocList(code);
  };
  const timer = setInterval(look, EVERY_MS);
  window.addEventListener("focus", look);
  document.addEventListener("visibilitychange", look);
  return () => {
    clearInterval(timer);
    window.removeEventListener("focus", look);
    document.removeEventListener("visibilitychange", look);
  };
}

/** The open folders of the tree, per viewer and project. */
export class OpenFolders {
  private readonly open: SvelteSet<string>;
  private readonly storageKey: string;

  constructor(code: string) {
    this.storageKey = `ticket.spa.docs.open.${code}`;
    this.open = new SvelteSet(this.read());
  }

  has(path: string): boolean {
    return this.open.has(path);
  }

  toggle(path: string): void {
    if (!this.open.delete(path)) this.open.add(path);
    this.write();
  }

  /** Show the tree's row of `path`, and what is in it if it is a folder. */
  reveal(path: string, folder: boolean): void {
    const wanted = folder && path !== "" ? [...foldersOf(path), path] : foldersOf(path);
    const shut = wanted.filter((at) => !this.open.has(at));
    if (shut.length === 0) return;
    for (const at of shut) this.open.add(at);
    this.write();
  }

  private read(): string[] {
    try {
      const stored: unknown = JSON.parse(localStorage.getItem(this.storageKey) ?? "[]");
      return Array.isArray(stored) ? stored.filter((path) => typeof path === "string") : [];
    } catch {
      return [];
    }
  }

  private write(): void {
    try {
      localStorage.setItem(this.storageKey, JSON.stringify([...this.open]));
    } catch {
      // private mode: the folds still work in memory
    }
  }
}
