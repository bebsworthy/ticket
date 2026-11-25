// What a commentable text is of, a ticket or a project document (TCK-qg4r):
// where CommentableDoc's comments come from and go to.

import { commentAdd, commentDelete, commentEdit, commentSetStatus } from "../api/comments.ts";
import { ApiError } from "../api/envelope.ts";
import { docCommentAdd, docCommentChange, docCommentDelete, type DocComment } from "../api/projectDocs.ts";
import type { CommentRow, CommentView, ContentTarget } from "../api/types.ts";
import { invalidate } from "../state/queries.svelte.ts";
import { buildCommentBody, type AnchorSpan } from "./commentDoc.ts";
import { nameOf } from "./docLinks.ts";
import { DOC_NAMES } from "./documents.ts";

export interface CommentSubject {
  /** The text's id among the page's: a ticket's document, or a path. */
  readonly target: string;
  /** What a thread calls it. */
  readonly name: string;
  /** The ticket whose assets a comment can show; a document has none. */
  readonly ticket: string | null;
  /** Is the comment on this text? */
  owns(row: CommentRow): boolean;
  /** `revision` is that of the text the span was selected in. */
  add(span: AnchorSpan, text: string, revision: string): Promise<CommentRow & { warning?: string }>;
  edit(cid: string, text: string): Promise<CommentRow>;
  setStatus(cid: string, status: CommentRow["status"]): Promise<CommentRow>;
  /** Gives the removed comment, which no read shows any more. */
  remove(cid: string): Promise<CommentRow | null>;
  /** A write landed: show what the server has now. */
  changed(): void;
}

export function ticketComments(id: string, target: ContentTarget): CommentSubject {
  return {
    target,
    name: DOC_NAMES[target],
    ticket: id,
    owns: (row) => (row as CommentView).target === target,
    add: (span, text) => commentAdd(id, buildCommentBody(target, span, text)),
    edit: (cid, text) => commentEdit(id, cid, text),
    setStatus: (cid, status) => commentSetStatus(id, cid, status),
    remove: async (cid) => (await commentDelete(id, cid)) as CommentView | null,
    changed: () => void invalidate(`/api/tasks/${id}`),
  };
}

export function documentComments(code: string, path: string): CommentSubject {
  return {
    target: path,
    name: nameOf(path),
    ticket: null,
    owns: (row) => (row as DocComment).path === path,
    add: ({ from, to }, text, hash) => docCommentAdd(code, { path, hash, from, to, text }),
    edit: (cid, text) => docCommentChange(code, cid, { text }),
    setStatus: (cid, status) => docCommentChange(code, cid, { status }),
    remove: (cid) => docCommentDelete(code, cid),
    changed: () => void invalidate("/api/docs"),
  };
}

/** Did the server refuse a write because the document is not the one it was
 * made from? */
export function textChanged(error: unknown): error is ApiError & { details: { hash: string } } {
  return (
    error instanceof ApiError && (error.details as { reason?: unknown } | null)?.reason === "document_changed"
  );
}
