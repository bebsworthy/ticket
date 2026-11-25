// The project's documents (TCK-k59a): its markdown as git sees it, and any
// file a document links to. The files on disk are the authority.

import { projectApiPath, request, withQuery } from "./envelope.ts";
import type { AssetKind, CommentRow } from "./types.ts";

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
  /** The open comments per path, in the list or not (TCK-qg4r). */
  comments: Record<string, number>;
  /** Why there are none: their log cannot be read. */
  comments_error?: string;
}

export interface DocComment extends CommentRow {
  path: string;
  file_missing: boolean;
  actor?: string;
}

export interface DocFile {
  path: string;
  title: string | null;
  kind: AssetKind;
  mime: string;
  size: number;
  stamp: string;
  hash: string;
  /** Only of UTF-8 markdown up to 1 MiB: the canonical text. */
  content?: string;
  /** With `content`: why a save would be refused (TCK-pk5y). */
  edit_refused?: string;
  /** Only of markdown: where they are in what this answers. */
  comments?: DocComment[];
  comments_error?: string;
  /** With `content`: the files it links to that git ignores and it opens
   * (TCK-tgxb). */
  ignored_links?: string[];
  /** Git ignores it: the document that links to it. Then none of `content`,
   * `edit_refused`, `comments`, markdown or not. */
  linked_from?: string;
}

export function docsList(code: string): Promise<DocList> {
  return request("GET", "/api/docs", undefined, code);
}

/** `from`: the document it is opened from, for a file git ignores. */
export function docFile(code: string, path: string, from?: string): Promise<DocFile> {
  return request("GET", withQuery("/api/docs/file", { path, from }), undefined, code);
}

/** Replace the text of `path`. `hash` is that of the file `content` was made
 * from; gives what is there now. */
export function docSave(code: string, body: { path: string; hash: string; content: string }): Promise<DocFile> {
  return request("PUT", "/api/docs/file", body, code);
}

/** Make a document where there is none. */
export function docCreate(code: string, body: { path: string; content: string }): Promise<DocFile> {
  return request("POST", "/api/docs/file", body, code);
}

/** The comments on `path`, whether or not it can be read. */
export function docComments(code: string, path: string): Promise<{ rows: DocComment[] }> {
  return request("GET", withQuery("/api/docs/comments", { path }), undefined, code);
}

/** `hash` is that of the file the span was selected in. */
export function docCommentAdd(
  code: string,
  body: { path: string; hash: string; from: string; to: string; text: string },
): Promise<DocComment> {
  return request("POST", "/api/docs/comments", body, code);
}

export function docCommentChange(
  code: string,
  cid: string,
  change: { text: string } | { status: "open" | "closed" },
): Promise<DocComment> {
  return request("PATCH", `/api/docs/comments/${encodeURIComponent(cid)}`, change, code);
}

export function docCommentDelete(code: string, cid: string): Promise<DocComment> {
  return request("DELETE", `/api/docs/comments/${encodeURIComponent(cid)}`, undefined, code);
}

/** The URL of a file's bytes (the asset byte routes' rules); `from` as for
 * `docFile`. */
export function docRawUrl(code: string, path: string, from?: string): string {
  return projectApiPath(withQuery("/api/docs/raw", { path, from }), code);
}
