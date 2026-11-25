// The project's documents (TCK-k59a): its markdown as git sees it, and any
// file a document links to. Read-only; the files on disk are the authority.

import { projectApiPath, request, withQuery } from "./envelope.ts";
import type { AssetKind } from "./types.ts";

export interface DocEntry {
  /** Relative to the project root. */
  path: string;
  /** Its first `# ` heading. */
  title: string | null;
  size: number;
  /** Opaque: it changes when the file does. */
  stamp: string;
  /** Left out of the tree (`[docs] exclude`); links to it open. */
  excluded: boolean;
}

export interface DocList {
  /** False without git; `reason` completes "Documents are listed from git, and …". */
  available: boolean;
  reason?: string;
  /** The tickets' folder, relative to the root. */
  task_dir: string;
  files: DocEntry[];
}

export interface DocFile {
  path: string;
  title: string | null;
  kind: AssetKind;
  mime: string;
  size: number;
  stamp: string;
  hash: string;
  /** Only of UTF-8 markdown up to 1 MiB. */
  content?: string;
}

export function docsList(code: string): Promise<DocList> {
  return request("GET", "/api/docs", undefined, code);
}

export function docFile(code: string, path: string): Promise<DocFile> {
  return request("GET", withQuery("/api/docs/file", { path }), undefined, code);
}

/** The URL of a file's bytes (the asset byte routes' rules). */
export function docRawUrl(code: string, path: string): string {
  return projectApiPath(withQuery("/api/docs/raw", { path }), code);
}
